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
use retex_engine::nodes::NodeRef;
use retex_font::LoadedFont;

use crate::with_engine;

/// Host-side state of the font loader.
#[derive(Default)]
pub struct FontState {
    loader: Option<retex_font::FontLoader>,
    /// The `location-precedence` set before the loader was made.
    precedence: Option<Vec<String>>,
    /// The number of `fonts.handlers.otf.addfeature` definitions.
    added: u32,
    /// Engine font id of each loaded font (by `LoadedFont` identity, and
    /// whether the request was `scaled`): luaotfload returns the id of a
    /// font already loaded for an equivalent request (e.g. `Latin Modern
    /// Math/B` when there is no bold) instead of a new font. Observed: a
    /// `scaled` request (a computed size) and an `at` request for the same
    /// size give two fonts.
    ids: HashMap<(usize, bool), u32>,
    /// Engine font id of each TeX metric file request (as written, and
    /// its size or negated scale): luaotfload returns the font of an
    /// identical request (observed: `cmr10` and `cmr10 scaled 1000` are
    /// one font, `cmr10 at 10pt` and `file:cmr10` others).
    tfm_ids: HashMap<(String, i32), u32>,
    /// Whether the installed luaotfload is older than 3.29 (read once
    /// from `luaotfload.sty`): those versions give fonts their design
    /// size (so `\fontname` has no `at` clause at that size), 3.29 gives
    /// them 0 (observed with 3.28 and 3.29).
    legacy_design_size: Option<bool>,
    /// Whether the log tells that the font name database was loaded.
    db_announced: bool,
    /// Whether a font was looked up by name (luaotfload then loads its
    /// lookup cache, if there is one, and says so in the log).
    lookup_announced: bool,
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
luaotfload.version = luaotfload.version or "3.29"
-- Letterspacing options (microtype replaces keepligature).
luaotfload.letterspace = luaotfload.letterspace or
  { keepligature = true, keeptogether = false, keepwordspacing = false }
luaotfload.features = luaotfload.features or { defaults = {}, global = {} }
local aux = luaotfload.aux or {}
luaotfload.aux = aux
for _, k in ipairs{"provides_script", "provides_language", "provides_feature",
    "get_math_dimension", "font_has_glyph", "slot_of_name", "gid_of_name"} do
  aux[k] = native["aux_" .. k]
end
aux.sprint_math_dimension = function(f, name)
  tex.sprint(-2, tostring(aux.get_math_dimension(f, name)))
end
-- The parser of font requests (luatexja reads the features asked for).
luaotfload.parsers = luaotfload.parsers or native.request_parsers()
-- The parts of the fontloader's `fonts` table that packages touch.
fonts = fonts or {}
fonts.names = fonts.names or {}
fonts.names.set_location_precedence = native.set_location_precedence
fonts.handlers = fonts.handlers or {}
fonts.handlers.otf = fonts.handlers.otf or {}
fonts.handlers.otf.readers = fonts.handlers.otf.readers or {}
fonts.handlers.otf.readers.loadshapes = native.load_shapes
fonts.hashes = fonts.hashes or {}
fonts.hashes.identifiers = fonts.hashes.identifiers or setmetatable({}, {
  __index = function(_, id) if type(id) == "number" then return font.getfont(id) end end })
-- The fontloader's parameters (unrounded) and characters of a font, by
-- id, kept once asked for; nil for fonts it did not load (polyglossia's
-- punctuation spacing reads the parameters).
local function font_hash(get)
  return setmetatable({}, { __index = function(t, id)
    if type(id) ~= "number" then return nil end
    local v = get(id)
    if v ~= nil then rawset(t, id, v) end
    return v
  end })
end
fonts.hashes.parameters = fonts.hashes.parameters or font_hash(native.font_parameters)
fonts.hashes.characters = fonts.hashes.characters or font_hash(function(id)
  if native.font_parameters(id) then return font.getfont(id).characters end
end)
fonts.hashes.quads = fonts.hashes.quads or {}
local apply_lua_features = native.load_features(native)
-- `fonts.handlers.otf.addfeature{ name = …, type = …, data = … }` (or
-- `addfeature(name, spec)`): features of the types `kern`,
-- `substitution`, `alternate`, `multiple`, `ligature` and
-- `chainsubstitution` apply to the fonts with the feature on that are
-- loaded afterwards (libertinus-otf's `+hv-kern`); other types are ignored.
-- A `dataset` is a list of such specifications, the steps of the feature.
fonts.handlers = fonts.handlers or {}
fonts.handlers.otf = fonts.handlers.otf or {}
local added = {}
local added_types = { kern = true, substitution = true, alternate = true,
  multiple = true, ligature = true, chainsubstitution = true }
fonts.handlers.otf.addfeature = fonts.handlers.otf.addfeature or function(name, spec)
  if type(name) == "table" then spec, name = name, name.name end
  if type(name) ~= "string" or type(spec) ~= "table" then return end
  local steps = {}
  for _, step in ipairs(type(spec.dataset) == "table" and spec.dataset or { spec }) do
    if type(step) == "table" then
      -- A step has the fields of the feature that it does not set
      -- (observed).
      if step ~= spec and not getmetatable(step) then setmetatable(step, { __index = spec }) end
      -- Without a type, a substitution (observed).
      if step.type == nil or added_types[step.type] then
        steps[#steps + 1] = step
      else
        log("addfeature", 'feature "' .. name .. '" of type "' .. tostring(step.type)
          .. '" ignored (retex does not support this type)')
      end
    end
  end
  local feature = { name = name, spec = spec, steps = steps, number = native.features_added() }
  for i, f in ipairs(added) do
    if f.name == name then added[i], feature = feature, nil break end
  end
  added[#added + 1] = feature
end
-- The steps to add to a font file that has the definitions up to number
-- `has`: calls the functions of the others, in luaotfload's order
-- (observed), with the file's data, which `rawdata` returns.
native.set_added_features(function(rawdata, has, record)
  for _, feature in ipairs(added) do
    for _, step in ipairs(feature.number > has and feature.steps or {}) do
      local name = step.name or feature.name
      local valid, initialize = step.valid, step.initialize
      if type(valid) ~= "function" or valid(rawdata(), step, name) then
        if type(initialize) == "function" then
          local again = initialize(step, rawdata())
          -- That of a step of a dataset is called for the next files only
          -- if it returns true (observed).
          if step ~= feature.spec and not again then step.initialize = false end
        end
        local data = step.data
        if type(data) == "function" then data = data(rawdata()) end
        if type(data) == "table" then
          -- The functions of the next steps see this one in the data.
          record(name, step, data)
        end
      end
    end
  end
end)
local initialized = false
luaotfload.main = native.quietly(function()
  if initialized then
    log("load", "Luaotfload initialization requested but is already loaded, ignoring.")
    return
  end
  initialized = true
  lb.provides_module({ name = "luaotfload", date = "2024-12-03", version = "3.29",
    description = "Lua based OpenType font support" })
  lb.provides_module({ name = "lualibs", date = "2023-07-13", version = "2.76",
    description = "ConTeXt Lua standard libraries." })
  lb.provides_module({ name = "lualibs-extended", date = "2023-07-13", version = "2.76",
    description = "ConTeXt Lua libraries -- extended collection." })
  -- luaotfload loads lualibs in lualatex, and a package's
  -- require("lualibs") finds it loaded and announces nothing (observed).
  -- Here lualibs is loaded then: its announcements are left out.
  do
    local provides = lb.provides_module
    function lb.provides_module(info)
      local name = type(info) == "table" and info.name
      if name == "lualibs" or name == "lualibs-extended" then
        return function(...) return lb.module_error(name, ...) end,
          function(...) return lb.module_warning(name, ...) end,
          function(...) return lb.module_info(name, ...) end
      end
      return provides(info)
    end
  end
  -- lualibs' global `utf` (luamml uses it).
  if not utf then utf = native.lualibs_utf() end
  -- lualibs' `table.copy(t)`: a deep copy, keys included, that keeps
  -- shared and cyclic tables shared and the metatables (luapstricks).
  if not table.copy then
    local function copy(t, tables)
      tables = tables or {}
      local c = {}
      if not tables[t] then tables[t] = c end
      for k, v in next, t do
        if type(k) == "table" then k = tables[k] or copy(k, tables) end
        if type(v) == "table" then v = tables[v] or copy(v, tables) end
        c[k] = v
      end
      local mt = getmetatable(t)
      if mt then setmetatable(c, mt) end
      return c
    end
    table.copy = copy
  end
  -- lualibs' `table.swapped(t, s)`: the values of `t` as keys and its
  -- keys as values, over a copy of `s` (babel 25.x's bidi code).
  if not table.swapped then
    table.swapped = function(t, s)
      local n = {}
      if s then for k, v in next, s do n[k] = v end end
      for k, v in next, t do n[v] = k end
      return n
    end
  end
  -- lualibs' `table.getn(t)`: `#t`, nil for nil (observed; piton,
  -- cartonaugh and lualinalg call it).
  if not table.getn then
    table.getn = function(t) if t ~= nil then return #t end end
  end
  -- The rest of lualibs that packages call (lualibs.lua).
  native.lualibs()
  -- The fontloader's definer, which luapstricks loads its fonts with
  -- (then `font.define` and `register`). Observed: `read` gives a font
  -- table, nil for a request it cannot resolve, and `register` nothing.
  -- A font defined here is registered already: its table stands for it
  -- in `font.define`.
  fonts.definers = fonts.definers or {}
  fonts.definers.read = fonts.definers.read or function(name, size)
    local id = native.define_font(name, size)
    if type(id) == "number" and id > 0 then return font.getfont(id) end
  end
  fonts.definers.register = fonts.definers.register or function() end
  -- The fontloader's `analyze(name, size)`: the request as a
  -- specification (luatexja reads `name` of its `psft:` fonts). Its
  -- shape, observed in lualatex (luaotfload 3.29): `lookup`, `name`,
  -- `sub` (false without a subfont), `style` ("b" of "/B"), `size`,
  -- `specification` (the request), `forced` (a `mode=`), and
  -- `features.raw` (as asked) and `features.normal` (the defaults of
  -- node mode, then the request's, keys lowercased, numbers numbers).
  fonts.definers.analyze = fonts.definers.analyze or function(name, size)
    local t = luaotfload.parsers.font_request:match(name) or { lookup = "anon", name = name }
    local raw = t.features or {}
    local normal = {
      abvm = true, blwm = true, calt = true, ccmp = true, clig = true,
      curs = true, dist = true, itlc = true, kern = true, liga = true,
      locl = true, mark = true, mkmk = true, rclt = true, rlig = true,
      language = "dflt", script = "dflt", mode = "node",
    }
    for k, v in next, raw do
      normal[string.lower(k)] = type(v) == "string" and tonumber(v) or v
    end
    return {
      lookup = t.lookup, name = t.name, sub = t.sub or false,
      style = t.modifiers and t.modifiers[1] or nil,
      size = size, specification = name,
      forced = type(raw.mode) == "string" and raw.mode or nil,
      features = { raw = raw, normal = normal },
    }
  end
  local cache = native.cache_dir()
  log("conf", 'Root cache directory is "' .. cache .. '".')
  -- As luaotfload does before loading the fontloader, which wants the
  -- attribute with index zero to be zero.
  tex.attribute[0] = 0
  -- luaotfload's set-up holds six Lua references (observed in the
  -- numbers box displays show for Lua data).
  native.reserve_lua_refs(6)
  local loader = kpse.find_file("fontloader-2023-12-28.lua", "lua") or "fontloader-2023-12-28.lua"
  log("init", 'Loading fontloader "fontloader-2023-12-28.lua" from kpse-resolved path "' .. loader .. '".')
  -- As the fontloader does: node properties are flushed with their
  -- nodes and inherited by copies, for good.
  node.direct.set_properties_mode(true, true)
  function node.direct.set_properties_mode() end
  lb.new_attribute("luaotfload@noligature")
  log("init", "Context OpenType loader version 3.134")
  -- luaotfload's node processor runs the pre_shaping_filter and
  -- post_shaping_filter callbacks around the shaping. They are only
  -- called once something is added to them.
  if not lb.callbacktypes.pre_shaping_filter then
    lb.create_callback("pre_shaping_filter", "list")
    lb.create_callback("post_shaping_filter", "reverselist")
  end
  -- Letterspacing (`kernfactor=f` or `letterspace=p`, p = 100 f, as
  -- microtype's \textls asks for): after shaping, a glyph of such a font
  -- that follows a glyph of one gets the font's quad times f before it.
  -- Observed with luaotfload 3.29: an adjacent glyph or whatsit gets a
  -- new font kern; a kern (not an italic correction) is enlarged; glue of
  -- positive width too, its stretch and shrink in proportion (not with
  -- `keepwordspacing`); penalties, rules, boxes and math get nothing.
  -- Discretionaries get the kerns inside their lists: the pre-break text
  -- after the glyph before, the post-break text before the glyph after,
  -- the replacement on both sides. Ligatures are split into their
  -- characters unless `keepligature` (true or a function of the direct
  -- node) keeps them. Processed glyphs get the attribute
  -- `luaotfload.letterspace_done`, so that a list packed again is not
  -- spaced twice.
  local letterspaced = {}
  local any_letterspaced = false
  local GLYPH_ID, KERN_ID, GLUE_ID, DISC_ID, WHATSIT_ID =
    node.id("glyph"), node.id("kern"), node.id("glue"), node.id("disc"), node.id("whatsit")
  local ITALIC = 3
  local ls_done
  local function ls_kern(amount, model)
    local k = node.new(KERN_ID, 0)
    k.kern = amount
    k.attr = model.attr
    return k
  end
  local function keep_ligature(n)
    local keep = luaotfload.letterspace.keepligature
    if type(keep) == "function" then
      return keep(node.direct.todirect(n))
    end
    return keep
  end
  -- The characters of ligature `n`, ligatures among them split too.
  local function split_ligature(n)
    local first, last
    local c = n.components
    while c do
      local nxt = c.next
      local parts = c.components and split_ligature(c) or node.copy(c)
      if c.components then
        parts.prev = nil
      else
        parts.next = nil
        parts.prev = nil
      end
      if last then
        last.next = parts
        parts.prev = last
      else
        first = parts
      end
      last = node.tail(parts)
      c = nxt
    end
    return first
  end
  local letterspace_list
  -- Adds the space before the glyph `after` that follows the list `head`
  -- (a discretionary's): the list's last node is to it what a glyph's
  -- predecessor is.
  local function space_after(head, after)
    local amount = letterspaced[after.font]
    local t = node.tail(head)
    local id = t.id
    if id == KERN_ID and t.subtype ~= ITALIC then
      t.kern = t.kern + amount
    elseif id == GLUE_ID then
      local w = t.width
      if w > 0 and not luaotfload.letterspace.keepwordspacing then
        local nw = w + amount
        t.stretch = math.floor(t.stretch * nw / w + 0.5)
        t.shrink = math.floor(t.shrink * nw / w + 0.5)
        t.width = nw
      end
    elseif id == GLYPH_ID or id == WHATSIT_ID then
      node.insert_after(head, t, ls_kern(amount, after))
    end
  end
  -- Spaces the glyph `n` after `last` (the glyph before it, if any).
  local function space_glyph(head, n, last)
    local amount = letterspaced[n.font]
    if not amount or not last or not letterspaced[last.font]
        or node.has_attribute(n, ls_done) then
      return head
    end
    local p = n.prev
    local id = p and p.id
    -- The first glyph of a discretionary's list follows `last` outside.
    if not p or id == GLYPH_ID or id == WHATSIT_ID then
      head = node.insert_before(head, n, ls_kern(amount, n))
    elseif id == KERN_ID and p.subtype ~= ITALIC then
      p.kern = p.kern + amount
    elseif id == GLUE_ID then
      local w = p.width
      if w <= 0 or luaotfload.letterspace.keepwordspacing then return head end
      local nw = w + amount
      p.stretch = math.floor(p.stretch * nw / w + 0.5)
      p.shrink = math.floor(p.shrink * nw / w + 0.5)
      p.width = nw
    else
      return head
    end
    node.set_attribute(n, ls_done, 1)
    return head
  end
  -- Letterspaces the list `head` whose glyph before is `last`; returns
  -- the new head and the last glyph.
  letterspace_list = function(head, last)
    local n = head
    while n do
      local id = n.id
      if id == GLYPH_ID then
        if n.components and letterspaced[n.font] and not keep_ligature(n) then
          local parts = split_ligature(n)
          local first = parts
          -- node.insert_before inserts one node, not a list.
          local list = {}
          while parts do
            list[#list + 1] = parts
            parts = parts.next
          end
          for _, p in ipairs(list) do
            head = node.insert_before(head, n, p)
          end
          head = node.remove(head, n)
          node.free(n)
          n = first
        end
        head = space_glyph(head, n, last)
        last = n
      elseif id == DISC_ID then
        -- A discretionary before any glyph is left alone (observed).
        if last and not node.has_attribute(n, ls_done) then
          local nxt = n.next
          local after = nxt and nxt.id == GLYPH_ID and letterspaced[nxt.font] and nxt
          local pre, post, replace = n.pre, n.post, n.replace
          local tail
          pre = letterspace_list(pre, last)
          post, tail = letterspace_list(post, nil)
          if post and tail and after and letterspaced[tail.font] then
            space_after(post, after)
          end
          if replace then
            replace, tail = letterspace_list(replace, last)
            if tail and after and letterspaced[tail.font] then
              space_after(replace, after)
            end
          elseif after and letterspaced[last.font] then
            replace = ls_kern(letterspaced[after.font], after)
          end
          n.pre, n.post, n.replace = pre, post, replace
          node.set_attribute(n, ls_done, 1)
        end
      end
      n = n.next
    end
    return head, last
  end
  local native_shape = native.node_processor
  local function shape(head, groupcode, size, packtype, direction)
    local result = native_shape(head, groupcode, size, packtype, direction)
    if not any_letterspaced or result == false then
      return result
    end
    local h = result == true and head or result
    if not h then return result end
    return (letterspace_list(h, nil))
  end
  -- The fontloader's own handler, which shapes a list (luatexko).
  nodes = nodes or {}
  nodes.simple_font_handler = nodes.simple_font_handler or function(head, ...)
    local result = head and shape(head, ...)
    if result == true or not result then return head end
    return result
  end
  local dispatch = shape
  local call_callback = lb.call_callback
  local function with_shaping_filters(head, groupcode, _, _, direction)
    if not direction then
      direction = tex.get("textdirection")
    else
      direction = direction == "TRT" and 1 or 0
    end
    local result = call_callback("pre_shaping_filter", head, groupcode, direction)
    if result == false then
      return false
    elseif result ~= true then
      head = result
    end
    result = shape(head, groupcode, nil, nil, direction)
    if result == false then
      node.flush_list(head)
      return nil
    elseif result ~= true then
      head = result
    end
    result = call_callback("post_shaping_filter", head, groupcode, direction)
    if result == false then
      node.flush_list(head)
      return nil
    elseif result == true then
      return head
    else
      return result
    end
  end
  local add_to_callback = lb.add_to_callback
  function lb.add_to_callback(name, ...)
    if name == "pre_shaping_filter" or name == "post_shaping_filter" then
      dispatch = with_shaping_filters
    end
    return add_to_callback(name, ...)
  end
  local function node_processor(head, groupcode, size, packtype, direction)
    return dispatch(head, groupcode, size, packtype, direction)
  end
  lb.add_to_callback("pre_linebreak_filter", node_processor, "luaotfload.node_processor")
  lb.add_to_callback("hpack_filter", node_processor, "luaotfload.node_processor")
  lb.add_to_callback("glyph_stream_provider", noop, "luaotfload.glyph_stream")
  -- Font colours (`color=RRGGBB[AA]`, `color=name[,AA]`): a font with one
  -- adds the colour handler to the callbacks below, which brackets its
  -- glyphs with whatsits of colour stack 0 for the colour and of a stack
  -- of its own for the transparency (observed).
  local colors, alphas = {}, {}
  local color_handler
  local custom_setcolor, custom_settransparent
  local function octet(s) return string.format("%.3g", tonumber(s, 16) / 255) end
  -- The result of exclusive callback `name` for `value`; nothing if no
  -- function is registered.
  local function call_registered(name, value)
    if #(lb.callback_descriptions(name) or {}) == 0 then return nil end
    local ok, s = pcall(lb.call_callback, name, value)
    if ok and type(s) == "string" then return s end
  end
  -- The colour and the alpha (two hex digits) of `value`. Observed: the
  -- `luaotfload.split_color` callback separates them if set; there is no
  -- alpha if it is FF or not two hex digits, and nothing without a colour.
  local function split_color(value)
    if #(lb.callback_descriptions("luaotfload.split_color") or {}) > 0 then
      return lb.call_callback("luaotfload.split_color", value)
    end
    local color, alpha = value:match("^(%x%x%x%x%x%x)(%x%x)$")
    if not color then color, alpha = value:match("^([^,]*),(.*)$") end
    color = color or value
    if color == "" then return nil end
    if alpha and (not alpha:match("^%x%x$") or alpha:upper() == "FF") then alpha = nil end
    return color, alpha
  end
  -- The colour literal for `value`, a colour in hex or a name: the
  -- `luaotfload.parse_color` callback (LaTeX's l3color) makes it if set,
  -- else hex is converted.
  local function color_literal(value)
    local s = call_registered("luaotfload.parse_color", value)
    if s then return s end
    local r, g, b = value:match("^(%x%x)(%x%x)(%x%x)$")
    return r and octet(r) .. " " .. octet(g) .. " " .. octet(b) .. " rg"
  end
  -- The graphics states of the transparencies, in the resources of the
  -- pages: added by pgf where it is loaded, which has a dictionary of its
  -- own for them (observed), else to `pdf.setpageresources`.
  local gstates = {}
  local function add_gstate(name, value)
    if gstates[name] then return end
    gstates[name] = true
    local entry = "/" .. name .. "<</ca " .. value .. ">>"
    local pgf = token.create("pgf@sys@addpdfresource@extgs@plain")
    if pgf.cmdname ~= "undefined_cs" then
      tex.runtoks(function()
        tex.sprint(-2, { pgf, token.new(0, 1), entry, token.new(0, 2) })
      end)
      return
    end
    local all = pdf.getpageresources() or ""
    local _, e = all:find("/ExtGState%s*<<")
    if e then
      all = all:sub(1, e) .. entry .. all:sub(e + 1)
    else
      all = all .. "/ExtGState<<" .. entry .. ">>"
    end
    pdf.setpageresources(all)
  end
  -- The literal for transparency `alpha`: made by the
  -- `luaotfload.parse_transparent` callback if set (l3opacity, with
  -- LaTeX's PDF management), which then adds the graphics state too.
  local function alpha_literal(alpha)
    local s = call_registered("luaotfload.parse_transparent", alpha)
    if s then return s end
    local value = alpha:match("^%x%x$") and octet(alpha)
    return value and "/TransGs" .. value .. " gs"
  end
  -- The colour stack of the transparencies: the one that
  -- `luaotfload.set_transparent_colorstack` gave, else a new one, made
  -- for the first glyph that needs it (observed).
  local alpha_stack
  local function get_alpha_stack()
    if type(alpha_stack) == "function" then alpha_stack = alpha_stack() end
    if not alpha_stack then
      alpha_stack = pdf.newcolorstack("/TransGs1 gs", "page", true)
      add_gstate("TransGs1", "1")
    end
    return alpha_stack
  end
  -- The literals of a value, parsed once (observed).
  local parsed = {}
  local function parse_color(value)
    local p = parsed[value]
    if not p then
      local color, alpha = split_color(value)
      p = { color and color_literal(color) or nil, alpha and alpha_literal(alpha) or nil }
      parsed[value] = p
    end
    return p[1], p[2]
  end
  -- Whether a callback of luaotfload's has a function of a package or of
  -- the document, besides those that stand for luaotfload's own.
  local function has_user_callback(name)
    for _, d in ipairs(lb.callback_descriptions(name) or {}) do
      if d:sub(1, 11) ~= "luaotfload." then return true end
    end
    return false
  end
  -- Calls the callbacks that change the table of a font before TeX has
  -- it. Observed: `patch_font` for a new OpenType font of the modes node
  -- and base, after the features defined in Lua; `patch_font_unsafe` for
  -- a font of mode=harf and a TeX font, and with the font's number for a
  -- request that gives a font defined before. The arguments are the
  -- table (or the number), the request and the number of the next font.
  local defined = {}
  local function patch_font(name, id, f, t)
    if t then
      -- What the table of a TeX font has too (observed).
      if t.format == nil then
        t.format, t.type = "unknown", "unknown"
        for _, k in ipairs { "properties", "shared", "resources", "MathConstants" } do
          t[k] = t[k] or {}
        end
      end
      local safe = t.properties and t.properties.mode ~= "plug" and t.format == "opentype"
      lb.call_callback(safe and "luaotfload.patch_font" or "luaotfload.patch_font_unsafe", t, name, f)
      native.patch_font(t, f)
    else
      lb.call_callback("luaotfload.patch_font_unsafe", f, name, id)
    end
  end
  local function define_font(name, size, id)
    local f = native.define_font(name, size, id)
    if type(f) == "number" and f > 0 and type(name) == "string" then
      local patched = has_user_callback("luaotfload.patch_font")
        or has_user_callback("luaotfload.patch_font_unsafe")
      local t = patched and not defined[f] and font.getfont(f) or nil
      -- `font.getfont` gives this table from now on, as in LuaTeX.
      if t then native.keep_table(t, f) end
      defined[f] = true
      apply_lua_features(name, f)
      if patched then patch_font(name, id, f, t) end
      local factor = tonumber(name:match("[:;]kernfactor=([-%d.]+)") or "")
      local percent = tonumber(name:match("[:;]letterspace=([-%d.]+)") or "")
      factor = factor or (percent and percent / 100)
      if factor and factor ~= 0 then
        local quad = font.getfont(f).parameters.quad
        letterspaced[f] = math.floor(factor * quad + 0.5)
        ls_done = ls_done or luatexbase.attributes["luaotfload.letterspace_done"]
        any_letterspaced = true
      end
      local value = name:match("[:;]color={?([^;}]+)}?")
      if value and not colors[f] and not alphas[f] then
        colors[f], alphas[f] = parse_color(value)
      end
      if colors[f] or alphas[f] then
        if not color_handler then
          color_handler = luaotfload.color_handler
          lb.add_to_callback("post_linebreak_filter", color_handler, "luaotfload.color_handler")
          lb.add_to_callback("hpack_filter", color_handler, "luaotfload.color_handler")
          lb.add_to_callback("post_mlist_to_hlist_filter", color_handler, "luaotfload.color_handler")
        end
      end
    end
    return f
  end
  local GLYPH, HLIST, VLIST, WHATSIT = node.id("glyph"), node.id("hlist"), node.id("vlist"), node.id("whatsit")
  local DISC = node.id("disc")
  local LINE = 1
  local function stack(command, data, id)
    local w = node.new("whatsit", "pdf_colorstack")
    w.stack = id or 0
    w.command = command
    if data then w.data = data end
    return w
  end
  local COLORSTACK = node.subtype("pdf_colorstack")
  -- Whether list `head` has a colour stack whatsit (a box coloured when
  -- it was packed).
  local function has_colorstack(head)
    for w in node.traverse_id(WHATSIT, head) do
      if w.subtype == COLORSTACK then return true end
    end
    return false
  end
  -- Ends the colour and the transparency of `state` before node `n` of
  -- `head`, or at its end; returns the new head.
  local function finish(head, n, state)
    for _, k in ipairs { "color", "alpha" } do
      if state[k] then
        local w = stack(2, nil, k == "alpha" and get_alpha_stack() or 0)
        if n then
          head = node.insert_before(head, n, w)
        else
          head = node.insert_after(head, node.tail(head), w)
        end
        state[k] = nil
      end
    end
    return head
  end
  -- The whatsit that changes `state[k]` to `new`, before `n`.
  local function change(head, n, state, k, new)
    local old = state[k]
    if new == old then return head end
    local id = 0
    if k == "alpha" then
      id = get_alpha_stack()
      local value = new and new:match("^/TransGs(%S+) gs$")
      if value then add_gstate("TransGs" .. value, value) end
    end
    state[k] = new
    return (node.insert_before(head, n, new and stack(old and 0 or 1, new, id) or stack(2, nil, id)))
  end
  -- Colours the glyphs of `head`, starting with the colour and the
  -- transparency of `state` and leaving those at its end there; returns
  -- the new head. Paragraph lines are coloured on their own. Other boxes
  -- are coloured as part of the list, the colour carried in and out of
  -- them (observed: luatexja's boxes of single characters get the push
  -- inside the first one, the pop at the end of the outer list), unless
  -- they have colour whatsits already; those and whatsits end a coloured
  -- run.
  local function colorize(head, state)
    local n = head
    while n do
      local id = n.id
      if id == GLYPH then
        -- luacolor's handler (`luaotfload.set_colorhandler`) colours the
        -- glyph itself (an attribute), with direct nodes; no colour stack
        -- whatsits then (observed: lualatex's glyphs get luacolor's
        -- attribute, and luacolor's literal comes at shipout). The
        -- transparency has its whatsits also then (observed).
        for _, h in ipairs { { custom_setcolor, colors, "color" },
                             { custom_settransparent, alphas, "alpha" } } do
          local set, value, k = h[1], h[2][n.font], h[3]
          if not set then
            head = change(head, n, state, k, value)
          elseif value then
            local d = node.direct
            local a, b = set(d.todirect(head), d.todirect(n), value)
            head, n = d.tonode(a), d.tonode(b)
          end
        end
      elseif id == DISC and custom_setcolor then
        -- The glyphs of the replacement text (an explicit hyphen's).
        if n.replace then
          for g in node.traverse_id(GLYPH, n.replace) do
            if custom_setcolor and colors[g.font] then
              local d = node.direct
              n.replace = d.tonode((custom_setcolor(d.todirect(n.replace), d.todirect(g), colors[g.font])))
            end
          end
        end
      elseif id == HLIST and n.subtype == LINE then
        head = finish(head, n, state)
        local inner = {}
        n.list = finish(colorize(n.list, inner), nil, inner)
      elseif (id == HLIST or id == VLIST) and n.list and not has_colorstack(n.list) then
        n.list = colorize(n.list, state)
      elseif id == HLIST or id == VLIST or id == WHATSIT then
        head = finish(head, n, state)
      end
      n = n.next
    end
    return head
  end
  function luaotfload.color_handler(head)
    if not head then return head end
    local state = {}
    return finish(colorize(head, state), nil, state)
  end
  lb.add_to_callback("define_font", define_font, "luaotfload.define_font")
  -- A package that takes luaotfload's define_font out of the callback to
  -- call it itself (luatexja) gets font tables from it, as luaotfload's
  -- is a function returning them: the tables of the native fonts, which
  -- stand for them when the callback returns them.
  local remove_from_callback = lb.remove_from_callback
  function lb.remove_from_callback(name, description)
    local f, d = remove_from_callback(name, description)
    if f == define_font then
      return function(...)
        local id = define_font(...)
        if type(id) == "number" then return font.getfont(id) or id end
        return id
      end, d
    end
    return f, d
  end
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
  -- Box displays show the character as UTF-8 (observed: "^^@" for 0
  -- and ^^^^^^ notation beyond Unicode).
  lb.add_to_callback("glyph_info", function(n)
    -- mode=harf glyphs show the text of their cluster (none for the
    -- cluster's other glyphs), else a ligature's characters.
    local p = node.getproperty(n)
    local info = p and p.glyph_info
    if info then return info end
    local text = native.harf_glyph_text(n.font, n.char)
    if text then return text end
    local c = n.char
    if c == 0 then return "^^@" end
    if c > 0x10FFFF then return string.format("^^^^^^%06x", c) end
    return utf8.char(c)
  end, "luaotfload.glyphinfo")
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
  -- The colour interface of luaotfload's colors module, set up by
  -- main() (l3backend checks for set_transparent_colorstack before
  -- hooking into parse_color).
  function luaotfload.add_colorscheme() end
  function luaotfload.set_colorhandler(cb) custom_setcolor = cb end
  function luaotfload.set_transparenthandler(cb) custom_settransparent = cb end
  function luaotfload.set_transparent_colorstack(id) alpha_stack = id end
  lb.create_callback("luaotfload.split_color", "exclusive", noop)
  lb.create_callback("luaotfload.parse_color", "exclusive", noop)
  lb.create_callback("luaotfload.parse_transparent", "exclusive", noop)
  return true
end)
return luaotfload
"#;

/// The font features defined in Lua.
const FEATURES_LUA: &str = include_str!("../data/fontfeatures.lua");

/// lualibs' `utf` table: the functions packages call, with the behaviour
/// observed in lualatex (`utf.byte` and `utf.sub` count characters as
/// `string.byte` and `string.sub` count bytes; `utf.len` and `utf.byte`
/// take an invalid byte for a character).
const UTF_LUA: &str = r#"
local u = {}
u.char = utf8.char
-- The length of the UTF-8 sequence at byte i of s, and whether it is
-- valid (an invalid byte is a sequence of one).
local function seqlen(s, i)
  local c = s:byte(i)
  local n = c < 0x80 and 1 or (c >= 0xF0 and c < 0xF5) and 4 or c >= 0xE0 and 3
    or c >= 0xC2 and 2 or 0
  if n <= 1 then return 1, n == 1 end
  for k = i + 1, i + n - 1 do
    local d = s:byte(k)
    if not d or d < 0x80 or d > 0xBF then return 1, false end
  end
  return n, true
end
-- Observed: each invalid byte counts as a character (luatexja's
-- process_input_buffer callback counts the characters of every line).
function u.len(s)
  local n = utf8.len(s)
  if n then return n end
  local i, len = 1, #s
  n = 0
  while i <= len do
    i = i + seqlen(s, i)
    n = n + 1
  end
  return n
end
-- As string.byte, counting characters (observed: utf.byte(s, i, j),
-- an invalid byte gives its value).
function u.byte(s, i, j)
  if not s then return end
  i = i or 1
  j = j or i
  local n = utf8.len(s)
  local codes
  if not n then
    codes = {}
    local k, len = 1, #s
    while k <= len do
      local m, ok = seqlen(s, k)
      codes[#codes + 1] = ok and utf8.codepoint(s, k) or s:byte(k)
      k = k + m
    end
    n = #codes
  end
  if i < 0 then i = n + i + 1 end
  if j < 0 then j = n + j + 1 end
  if i < 1 then i = 1 end
  if j > n then j = n end
  if i > j then return end
  if codes then return table.unpack(codes, i, j) end
  return utf8.codepoint(s, utf8.offset(s, i), utf8.offset(s, j))
end
function u.sub(s, i, j)
  local n = utf8.len(s) or 0
  i = i or 1
  j = j or -1
  if i < 0 then i = math.max(n + i + 1, 1) elseif i == 0 then i = 1 end
  if j < 0 then j = n + j + 1 elseif j > n then j = n end
  if i > j then return "" end
  local b = utf8.offset(s, i)
  local e = utf8.offset(s, j + 1)
  return s:sub(b, (e or #s + 1) - 1)
end
-- As lualibs has them (observed).
u.characters = string.utfcharacters
u.values = string.utfvalues
return u
"#;

/// Installs the `luaotfload-main` module (in `package.preload`).
pub fn install(lua: &Lua) -> mlua::Result<()> {
    lua.set_app_data(Rc::new(RefCell::new(FontState::default())));
    let native = lua.create_table()?;
    native.set(
        "define_font",
        lua.create_function(
            |lua, (name, size, _id): (mlua::LuaString, i64, Option<i64>)| {
                let name = name.to_str()?.to_owned();
                let t0 = std::time::Instant::now();
                let before = with_engine(lua, |e| {
                    e.work_begin(retex_engine::profile::Work::Fonts);
                    e.fonts.fonts.len()
                })?;
                let r = define_font(lua, &name, size as i32);
                with_engine(lua, Engine::work_end)?;
                // A new font keeps the table built for it (font.getfont).
                if let Ok(Value::Integer(id)) = &r
                    && *id >= before as i64
                {
                    crate::fontlib::mark_callback_font(lua, *id as u32)?;
                }
                retex_engine::timing::FONTS.with(|a| a.add(t0));
                // A new font holds Lua references, as in LuaTeX (observed in
                // the numbers box displays show for Lua data).
                with_engine(lua, |e| {
                    for _ in before..e.fonts.fonts.len() {
                        e.nodes.lua_refs.font_defined(true);
                    }
                })?;
                r
            },
        )?,
    )?;
    native.set(
        "quietly",
        lua.create_function(|lua, f: mlua::Function| {
            lua.create_function(move |lua, ()| {
                crate::callback::quietly(lua, || f.call::<Value>(()))
            })
        })?,
    )?;
    native.set(
        "reserve_lua_refs",
        lua.create_function(|lua, n: i64| {
            with_engine(lua, |e| {
                for _ in 0..n {
                    e.nodes.lua_refs.take();
                }
            })
        })?,
    )?;
    native.set(
        "node_processor",
        lua.create_function(|lua, args: mlua::MultiValue| {
            // As the callbacks: head, group, size, packtype, direction.
            let head = args.front().cloned().unwrap_or(Value::Nil);
            let rtl = match args.get(4) {
                Some(Value::String(s)) => s.as_bytes() == b"TRT",
                Some(Value::Integer(d)) => *d == 1,
                // No direction (the cells of an alignment): `\textdir`.
                _ => with_engine(lua, |e| {
                    e.dir_param(retex_engine::primitives_gen::assign_dir::TEXTDIR) == 1
                })?,
            };
            let h = match &head {
                Value::UserData(u) => u
                    .borrow::<crate::nodelib::LNode>()
                    .ok()
                    .map(|n| NodeRef(n.0)),
                _ => None,
            };
            if let Some(h) = h {
                let nh = with_engine(lua, |e| process_list(e, h, rtl))?;
                for (n, l, r) in crate::otfnodes::take_injections() {
                    crate::nodelib::set_injections(lua, n, l, r)?;
                }
                for (n, text) in crate::otfactual::take_glyph_infos() {
                    crate::nodelib::set_glyph_info(lua, n, &text)?;
                }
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
        "harf_glyph_text",
        lua.create_function(|lua, (font, c): (i64, i64)| {
            let text = with_engine(lua, |e| {
                let f = u32::try_from(font)
                    .ok()
                    .filter(|&f| e.font_exists(f as i32))?;
                let lf = loaded_font(e, f)?;
                if lf.request.mode != retex_font::request::Mode::Harf {
                    return None;
                }
                let t = lf.tex.tounicode(u32::try_from(c).ok()?);
                (t.len() > 1).then(|| t.into_iter().filter_map(char::from_u32).collect::<String>())
            })?;
            Ok(text)
        })?,
    )?;
    native.set(
        "font_parameters",
        lua.create_function(|lua, id: i64| {
            let Some(lf) = with_engine(lua, |e| {
                u32::try_from(id)
                    .ok()
                    .filter(|&f| e.font_exists(f as i32))
                    .and_then(|f| loaded_font(e, f))
            })?
            else {
                return Ok(None);
            };
            let p = loader_parameters(lua, &lf)?;
            Ok(Some(p))
        })?,
    )?;
    // `fonts.names.set_location_precedence{"local", "texmf", "system"}`
    // (libertine, newtx…): for the fonts loaded after it.
    native.set(
        "set_location_precedence",
        lua.create_function(|lua, list: Option<mlua::Table>| {
            let names: Vec<String> = match list {
                Some(t) => t
                    .sequence_values::<String>()
                    .filter_map(Result::ok)
                    .collect(),
                None => return Ok(()),
            };
            let state = lua
                .app_data_ref::<Rc<RefCell<FontState>>>()
                .map(|s| s.clone())
                .ok_or_else(|| mlua::Error::runtime("font state missing"))?;
            let mut st = state.borrow_mut();
            if let Some(l) = st.loader.as_mut() {
                l.set_location_precedence(&names);
            }
            st.precedence = Some(names);
            Ok(())
        })?,
    )?;
    native.set(
        "load_features",
        lua.create_function(|lua, native: mlua::Table| {
            lua.load(FEATURES_LUA)
                .set_name("=luaotfload-features")
                .call::<mlua::Function>(native)
        })?,
    )?;
    native.set(
        "update_font",
        lua.create_function(|lua, (t, f, space): (mlua::Table, u32, Option<f64>)| {
            crate::fonttable::update_font(lua, &t, f)?;
            with_engine(lua, |e| {
                e.fonts.fonts[f as usize].shaped_space = space.map(|x| x.round() as i32);
            })
        })?,
    )?;
    // Gives font `f` what the `luaotfload.patch_font` callbacks changed
    // in its table.
    native.set(
        "patch_font",
        lua.create_function(|lua, (t, f): (mlua::Table, u32)| {
            crate::fonttable::patch_font(lua, &t, f)
        })?,
    )?;
    native.set(
        "keep_table",
        lua.create_function(|lua, (t, f): (mlua::Table, u32)| {
            crate::fontlib::keep_built_table(lua, f, &t)
        })?,
    )?;
    // The width HarfBuzz gives to a space alone in font `f`.
    native.set(
        "harf_space",
        lua.create_function(|lua, f: u32| {
            let lf = with_engine(lua, |e| loaded_font(e, f))?;
            Ok(lf.and_then(|lf| lf.harf()?.space_width(&lf.tex, &[], &[])))
        })?,
    )?;
    native.set(
        "features_added",
        lua.create_function(|lua, ()| {
            let state = lua
                .app_data_ref::<Rc<RefCell<FontState>>>()
                .map(|s| s.clone())
                .ok_or_else(|| mlua::Error::runtime("font state missing"))?;
            let mut st = state.borrow_mut();
            st.added += 1;
            Ok(st.added)
        })?,
    )?;
    native.set(
        "set_added_features",
        lua.create_function(|lua, f: mlua::Function| {
            lua.set_named_registry_value(ADDED_FEATURES_KEY, f)
        })?,
    )?;
    native.set(
        "cache_dir",
        lua.create_function(|lua, ()| with_engine(lua, names_cache_dir))?,
    )?;
    let parsers = lua
        .load(include_str!("request.lua"))
        .set_name("=luaotfload-parsers")
        .into_function()?;
    native.set("request_parsers", parsers)?;
    let utf = lua
        .load(UTF_LUA)
        .set_name("=lualibs-unicode")
        .into_function()?;
    native.set("lualibs_utf", utf)?;
    let lualibs = lua
        .load(include_str!("lualibs.lua"))
        .set_name("=lualibs")
        .into_function()?;
    native.set("lualibs", lualibs)?;
    crate::otfaux::install(lua, &native)?;
    crate::otfshapes::install(lua, &native)?;
    let loader = lua.create_function(move |lua, ()| {
        // Like `require` of the real module: it fails where luaotfload
        // cannot be found (l3build sandboxes without the search tree).
        let kpse: mlua::Table = lua.globals().get("kpse")?;
        let find: mlua::Function = kpse.get("find_file")?;
        if find.call::<Value>(("luaotfload-main.lua", "lua"))?.is_nil() {
            return Err(mlua::Error::runtime("module 'luaotfload-main' not found"));
        }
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
    // retex stands in for luahbtex, whose `luaharfbuzz` module packages
    // probe for (expl3's \c_sys_engine_exec_str is `luahbtex` when
    // `require 'luaharfbuzz'` succeeds). Shaping is native, so the module
    // only has the version information; its classes are empty.
    let harfbuzz = lua
        .load(
            r#"local hb = { shapers = function() return "graphite2", "ot", "fallback" end,
                            version = function() return "12.3.2" end }
               for _, k in ipairs{"Blob", "Buffer", "Direction", "Face", "Feature", "Font",
                                  "Language", "Script", "Tag", "Variation", "ot", "unicode"} do
                 hb[k] = {}
               end
               return function() return hb end"#,
        )
        .set_name("=[luaharfbuzz]")
        .call::<mlua::Function>(())?;
    preload.set("luaharfbuzz", harfbuzz)?;
    Ok(())
}

/// A glyph in the data of an added feature: a glyph name or a character
/// (a string), or a character code.
fn glyph_key(v: &Value) -> Option<retex_font::GlyphKey> {
    match v {
        Value::String(s) => Some(retex_font::GlyphKey::Name(s.to_str().ok()?.to_owned())),
        Value::Integer(c) => u32::try_from(*c).ok().map(retex_font::GlyphKey::Char),
        Value::Number(c) if c.fract() == 0.0 && *c >= 0.0 => {
            Some(retex_font::GlyphKey::Char(*c as u32))
        }
        _ => None,
    }
}

/// A list of glyphs: a table of glyphs, or one glyph (a string of
/// space-separated glyphs for `split`, as ligature components may be).
fn glyph_keys(v: &Value, split: bool) -> mlua::Result<Vec<retex_font::GlyphKey>> {
    Ok(match v {
        Value::Table(t) => {
            let mut out = Vec::new();
            for v in t.sequence_values::<Value>() {
                out.extend(glyph_key(&v?));
            }
            out
        }
        Value::String(s) if split => s
            .to_str()?
            .split_whitespace()
            .map(|n| retex_font::GlyphKey::Name(n.to_owned()))
            .collect(),
        v => glyph_key(v).into_iter().collect(),
    })
}

/// The lookup of an added feature of type `kind` with data `data`, if
/// the type is one of the substitutions.
fn added_lookup(kind: &str, data: &mlua::Table) -> mlua::Result<Option<retex_font::AddedLookup>> {
    use retex_font::AddedLookup as L;
    let mut pairs = Vec::new();
    for entry in data.pairs::<Value, Value>() {
        let (k, v) = entry?;
        if let Some(k) = glyph_key(&k) {
            pairs.push((k, v));
        }
    }
    Ok(Some(match kind {
        "substitution" => L::Substitution(
            pairs
                .iter()
                .filter_map(|(k, v)| Some((k.clone(), glyph_key(v)?)))
                .collect(),
        ),
        "alternate" | "multiple" | "ligature" => {
            let mut out = Vec::new();
            for (k, v) in pairs {
                out.push((k, glyph_keys(&v, kind == "ligature")?));
            }
            match kind {
                "alternate" => L::Alternate(out),
                "multiple" => L::Multiple(out),
                _ => L::Ligature(out),
            }
        }
        _ => return Ok(None),
    }))
}

/// The glyph sets of a chain rule's `before`, `current` or `after`.
fn glyph_sets(rule: &mlua::Table, key: &str) -> mlua::Result<Vec<Vec<retex_font::GlyphKey>>> {
    let Value::Table(t) = rule.get::<Value>(key)? else {
        return Ok(Vec::new());
    };
    let mut out = Vec::new();
    for v in t.sequence_values::<Value>() {
        out.push(glyph_keys(&v?, true)?);
    }
    Ok(out)
}

/// The `lookups` of a chain rule: what to do at each of the `n` positions
/// of its `current` (see `retex_font::ChainRule`).
fn chain_actions(lookups: &Value, n: usize) -> mlua::Result<Vec<retex_font::ChainAction>> {
    use retex_font::ChainAction as A;
    let Value::Table(lookups) = lookups else {
        return Ok(vec![A::Keep; n]);
    };
    let values = (1..=n)
        .map(|k| lookups.raw_get::<Value>(k))
        .collect::<mlua::Result<Vec<_>>>()?;
    let nil = if n > 1 && values.iter().any(|v| !v.is_nil()) {
        A::Delete
    } else {
        A::Keep
    };
    Ok(values
        .iter()
        .map(|v| match v {
            Value::Nil => nil,
            Value::Integer(0) => A::Delete,
            Value::Number(x) if *x == 0.0 => A::Delete,
            Value::Integer(k) if *k >= 1 => A::Apply(*k as usize - 1),
            Value::Number(x) if *x >= 1.0 && x.fract() == 0.0 => A::Apply(*x as usize - 1),
            _ => A::Keep,
        })
        .collect())
}

/// The feature that `fonts.handlers.otf.addfeature` defines with `spec`
/// (its `type`, and the `lookups` of a chained substitution) and its data;
/// `None` for a type retex does not support.
fn added_feature(
    spec: &mlua::Table,
    data: &mlua::Table,
) -> mlua::Result<Option<retex_font::AddedFeature>> {
    let kind = spec
        .get::<Option<String>>("type")?
        .unwrap_or_else(|| "substitution".to_owned());
    match kind.as_str() {
        // The data maps each first glyph to the second glyphs and their
        // kerns (font units).
        "kern" => {
            let mut pairs = Vec::new();
            for entry in data.pairs::<Value, Value>() {
                let (l, rights) = entry?;
                let (Some(l), Value::Table(rights)) = (glyph_key(&l), rights) else {
                    continue;
                };
                for entry in rights.pairs::<Value, Value>() {
                    let (r, k) = entry?;
                    let k = match k {
                        Value::Integer(k) => k as f64,
                        Value::Number(k) => k,
                        _ => continue,
                    };
                    if let Some(r) = glyph_key(&r) {
                        pairs.push((l.clone(), r, k.round() as i32));
                    }
                }
            }
            Ok(Some(retex_font::AddedFeature::Kern(pairs)))
        }
        "chainsubstitution" => {
            let mut lookups = Vec::new();
            if let Value::Table(ls) = spec.get::<Value>("lookups")? {
                for l in ls.sequence_values::<Value>() {
                    let l = match l? {
                        Value::Table(l) => {
                            let kind: String = l.get::<Option<String>>("type")?.unwrap_or_default();
                            match l.get::<Value>("data")? {
                                Value::Table(d) => added_lookup(&kind, &d)?,
                                _ => None,
                            }
                        }
                        _ => None,
                    };
                    // A lookup retex cannot read substitutes nothing.
                    lookups.push(l.unwrap_or(retex_font::AddedLookup::Substitution(Vec::new())));
                }
            }
            let mut rules = Vec::new();
            if let Value::Table(rs) = data.get::<Value>("rules")? {
                for r in rs.sequence_values::<Value>() {
                    let Value::Table(r) = r? else { continue };
                    let current = glyph_sets(&r, "current")?;
                    let actions = chain_actions(&r.get("lookups")?, current.len())?;
                    rules.push(retex_font::ChainRule {
                        before: glyph_sets(&r, "before")?,
                        current,
                        after: glyph_sets(&r, "after")?,
                        actions,
                    });
                }
            }
            Ok(Some(retex_font::AddedFeature::Chain { lookups, rules }))
        }
        k => Ok(added_lookup(k, data)?.map(retex_font::AddedFeature::Lookup)),
    }
}

/// Registry key of the function that gives the steps to add to a file.
const ADDED_FEATURES_KEY: &str = "retex.luaotfload.added_features";

/// The scripts and languages of the `features` of a specification.
fn added_systems(spec: &mlua::Table) -> mlua::Result<Option<retex_font::AddedSystems>> {
    let Value::Table(scripts) = spec.get::<Value>("features")? else {
        return Ok(None);
    };
    let text = |v: &Value| match v {
        Value::String(s) => Some(s.to_string_lossy()),
        _ => None,
    };
    let mut out = Vec::new();
    for entry in scripts.pairs::<Value, Value>() {
        let (script, languages) = entry?;
        let (Some(script), Value::Table(languages)) = (text(&script), languages) else {
            continue;
        };
        // `{ dflt = true }` or `{ "dflt" }`.
        let mut list = Vec::new();
        for entry in languages.pairs::<Value, Value>() {
            let (k, v) = entry?;
            match text(&k) {
                Some(k) if !matches!(v, Value::Nil | Value::Boolean(false)) => list.push(k),
                Some(_) => {}
                None => list.extend(text(&v)),
            }
        }
        out.push((script, list));
    }
    Ok(Some(out))
}

/// Whether Lua takes `v` as true.
fn truthy(v: &Value) -> bool {
    !matches!(v, Value::Nil | Value::Boolean(false))
}

/// The `position` of a specification, 1 for `prepend`.
fn added_position(spec: &mlua::Table) -> mlua::Result<Option<i64>> {
    Ok(match spec.get::<Value>("position")? {
        Value::Integer(p) => Some(p),
        Value::Number(p) => Some(p as i64),
        _ => truthy(&spec.get("prepend")?).then_some(1),
    })
}

/// The features added with `fonts.handlers.otf.addfeature` after definition
/// number `has`, for the file of `font`, whose data their functions get.
fn added_steps(
    lua: &Lua,
    font: &Arc<LoadedFont>,
    has: u32,
) -> mlua::Result<Vec<retex_font::AddedStep>> {
    let lf = font.clone();
    let rawdata = lua.create_function(move |lua, ()| {
        let resources = crate::otfdata::resources(lua, &lf)?;
        crate::otfdata::rawdata(lua, &lf, resources)
    })?;
    let out = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let (lf, steps) = (font.clone(), out.clone());
    let record = lua.create_function(
        move |lua, (name, spec, data): (String, mlua::Table, mlua::Table)| {
            let Some(feature) = added_feature(&spec, &data)? else {
                return Ok(());
            };
            let step = retex_font::AddedStep {
                name,
                position: added_position(&spec)?,
                systems: added_systems(&spec)?,
                nocheck: truthy(&spec.get("nocheck")?),
                feature,
            };
            if retex_font::applies_to(&step, &lf.file) {
                crate::otfdata::add_sequence(lua, &lf, &step)?;
                steps.borrow_mut().push(step);
            }
            Ok(())
        },
    )?;
    let add: mlua::Function = lua.named_registry_value(ADDED_FEATURES_KEY)?;
    add.call::<()>((rawdata, has, record))?;
    let steps = out.take();
    Ok(steps)
}

/// The fontloader's parameters of font `lf` (unrounded): those of its
/// Lua table and of `fonts.hashes.parameters`.
pub(crate) fn loader_parameters(lua: &Lua, lf: &LoadedFont) -> mlua::Result<mlua::Table> {
    let t = &lf.tex;
    let p = lua.create_table()?;
    for (k, v) in retex_font::texfont::LOADER_PARAMS
        .iter()
        .zip(t.loader_params)
    {
        let spacing = matches!(*k, "space_stretch" | "space_shrink" | "extra_space");
        let v = if spacing && v == 0.0 {
            // Monospaced fonts: integer zeros (observed).
            Value::Integer(0)
        } else {
            Value::Number(v)
        };
        match k.parse::<i64>() {
            Ok(n) => p.set(n, v)?,
            Err(_) => p.set(*k, v)?,
        }
    }
    let factor = t.size_f64 / f64::from(t.units_per_em);
    for k in ["factor", "hfactor", "vfactor"] {
        p.set(k, factor)?;
    }
    for k in ["size", "scaledpoints", "textsize"] {
        p.set(k, t.size)?;
    }
    p.set("units", t.units_per_em)?;
    p.set("extrafactor", 1)?;
    for k in ["mathsize", "mode", "width"] {
        p.set(k, 0)?;
    }
    Ok(p)
}

/// The directory of luaotfload's font names database: in the first
/// directory of `TEXMFCACHE` that can be written (observed: with
/// `TEXMFCACHE=$TEXMFSYSVAR:$TEXMFVAR`, the default, and a system tree
/// that is not writable, `TEXMFVAR`), and that `openout_any` accepts.
fn names_cache_dir(e: &mut retex_engine::Engine) -> String {
    let Some(k) = e.kpse.as_ref() else {
        return String::new();
    };
    let k = k.borrow();
    let writable = |dir: &str| {
        let probe =
            std::path::Path::new(dir).join(format!(".retex-probe-{}", retex_kpath::process_id()));
        let ok = std::fs::File::create(&probe).is_ok();
        let _ = std::fs::remove_file(&probe);
        ok
    };
    let root = k
        .var_value("TEXMFCACHE")
        .unwrap_or_default()
        .split(retex_kpath::SEP)
        .find(|d| {
            !d.is_empty() && k.name_ok(d, retex_kpath::Access::Write, true).is_ok() && writable(d)
        })
        .map(str::to_owned)
        .or_else(|| k.var_value("TEXMFVAR"))
        .unwrap_or_default();
    format!("{root}/luatex-cache/generic/names")
}

/// Whether the `luaotfload.sty` found is older than version 3.29 (its
/// `\ProvidesPackage` line, `[2024/02/14 v3.28 …]`).
fn legacy_luaotfload(e: &mut Engine) -> bool {
    let Some(path) = e.kpse.as_ref().and_then(|k| {
        k.borrow_mut()
            .find_file("luaotfload.sty", retex_kpath::FileFormat::Tex)
    }) else {
        return false;
    };
    let Ok(text) = std::fs::read(path) else {
        return false;
    };
    let text = String::from_utf8_lossy(&text);
    let Some(at) = text.find("\\ProvidesPackage{luaotfload}") else {
        return false;
    };
    let rest = &text[at..];
    let Some(v) = rest.find(" v").map(|i| &rest[i + 2..]) else {
        return false;
    };
    let ver: String = v
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == '.')
        .collect();
    let mut parts = ver.split('.').map(|p| p.parse::<u32>().unwrap_or(0));
    let (major, minor) = (parts.next().unwrap_or(0), parts.next().unwrap_or(0));
    (major, minor) < (3, 29) && major > 0
}

/// Loads a font for the `define_font` callback and registers it with the
/// engine. Returns the engine font id, or nil if the font cannot be loaded.
fn define_font(lua: &Lua, name: &str, size: i32) -> mlua::Result<Value> {
    let state = lua
        .app_data_ref::<Rc<RefCell<FontState>>>()
        .map(|s| s.clone())
        .ok_or_else(|| mlua::Error::runtime("font state missing"))?;
    if let Some(&id) = state.borrow().tfm_ids.get(&(name.to_owned(), size)) {
        return Ok(Value::Integer(i64::from(id)));
    }
    let remember = |id: u32| {
        state
            .borrow_mut()
            .tfm_ids
            .insert((name.to_owned(), size), id);
    };
    // An anonymous request is a TeX metric file if there is one (the
    // first step of luaotfload's "tex,path,name" anonymous lookup).
    if let Ok(req) = retex_font::FontRequest::parse(name)
        && let retex_font::FontSource::Any(base) = &req.source
    {
        let (first_new, id) = with_engine(lua, |e| {
            let first_new = e.fonts.fonts.len() as u32;
            let f = e.load_tfm_font(base.as_bytes(), size, name.as_bytes());
            if let Some(f) = f {
                e.check_lua_loaded_font(f, true);
            }
            (first_new, f)
        })?;
        if let Some(i) = id {
            remember(i);
            // Observed: the local fonts a virtual font loads are shared
            // with later requests for the same name at the same size
            // (`aer9` loads `cmr9`, which `\font\x=cmr9 at 9pt` then
            // gets); not the loaded fonts it reuses (at 10pt, the format's
            // `cmr10`).
            let locals = with_engine(lua, |e| e.virtual_font_locals(i))?;
            let mut st = state.borrow_mut();
            for (n, s, l) in locals.into_iter().filter(|l| l.2 >= first_new) {
                st.tfm_ids
                    .entry((String::from_utf8_lossy(&n).into_owned(), s))
                    .or_insert(l);
            }
            return Ok(Value::Integer(i64::from(i)));
        }
    }
    // luaotfload loads its font name database for the first font that is
    // no TeX metric file (also for file lookups) and says so in the log.
    {
        if !state.borrow().db_announced {
            state.borrow_mut().db_announced = true;
            let dir = with_engine(lua, names_cache_dir)?;
            let texio: mlua::Table = lua.globals().get("texio")?;
            let write: mlua::Function = texio.get("write_nl")?;
            write.call::<()>((
                "log",
                format!(
                    "luaotfload | db : Font names database loaded from {dir}/luaotfload-names.luc.gz"
                ),
            ))?;
        }
        // A lookup by name: `name:`, or an anonymous request that is no
        // file's path.
        let by_name = match retex_font::FontRequest::parse(name).map(|r| r.source) {
            Ok(retex_font::FontSource::Name(_)) => true,
            Ok(retex_font::FontSource::Any(s)) => !std::path::Path::new(&s).is_file(),
            _ => false,
        };
        if by_name && !state.borrow().lookup_announced {
            state.borrow_mut().lookup_announced = true;
            let cache = format!(
                "{}/luaotfload-lookup-cache.luc",
                with_engine(lua, names_cache_dir)?
            );
            if std::path::Path::new(&cache).is_file() {
                let texio: mlua::Table = lua.globals().get("texio")?;
                let write: mlua::Function = texio.get("write_nl")?;
                write.call::<()>((
                    "log",
                    format!("luaotfload | cache : Lookup cache loaded from {cache}."),
                ))?;
            }
        }
    }
    with_engine(lua, |e| {
        let mut st = state.borrow_mut();
        if st.loader.is_none() {
            let k = e
                .kpse
                .clone()
                .ok_or_else(|| "kpathsea unavailable".to_owned())?;
            let mut l = retex_font::FontLoader::new(k);
            l.set_spec_outlines(e.spec_font_outlines);
            if let Some(p) = &st.precedence {
                l.set_location_precedence(p);
            }
            st.loader = Some(l);
        }
        Ok::<(), String>(())
    })?
    .map_err(mlua::Error::runtime)?;
    // The features added since the file's previous font. Their functions
    // may load fonts: the state is not borrowed meanwhile.
    let bare = {
        let mut st = state.borrow_mut();
        let last = st.added;
        st.loader
            .as_mut()
            .filter(|_| last > 0)
            .and_then(|l| l.without_added(name, size, last).ok().flatten())
            .map(|(bare, has)| (bare, has, last))
    };
    if let Some((bare, has, last)) = bare {
        let steps = added_steps(lua, &bare, has)?;
        if let Some(l) = state.borrow_mut().loader.as_mut() {
            l.add_features(&bare.file, steps, last);
        }
    }
    let loaded: Result<Arc<LoadedFont>, String> = state
        .borrow_mut()
        .loader
        .as_mut()
        .ok_or_else(|| "font loader missing".to_owned())
        .and_then(|l| l.load(name, size).map_err(|e| e.to_string()));
    // What the request asks that is ignored: warnings in retex's default
    // mode (the compatibility mode keeps lualatex's log).
    let notes = state
        .borrow_mut()
        .loader
        .as_mut()
        .map(retex_font::FontLoader::take_notes)
        .unwrap_or_default();
    if !notes.is_empty() {
        with_engine(lua, |e| {
            let at = e.source_location();
            if let Some(list) = e.diagnostics.as_mut() {
                for n in notes {
                    let mut d = retex_engine::diag::Diagnostic::new(
                        retex_engine::diag::Severity::Warning,
                        n,
                    );
                    if let Some((file, line, _, _)) = &at {
                        d.file = Some(file.clone());
                        d.line = Some(*line);
                    }
                    list.push(d);
                }
            }
        })?;
    }
    let Ok(font) = loaded else {
        // luaotfload falls back to TeX metric files (e.g. `cmr10`).
        let plain = name.strip_prefix("file:").unwrap_or(name);
        let plain = plain.split(':').next().unwrap_or(plain).to_owned();
        let id = with_engine(lua, |e| {
            let f = e.load_tfm_font(plain.as_bytes(), size, name.as_bytes());
            if let Some(f) = f {
                e.check_lua_loaded_font(f, true);
            }
            f
        })?;
        if let Some(i) = id {
            remember(i);
        }
        return Ok(id.map_or(Value::Nil, |i| Value::Integer(i64::from(i))));
    };
    // The font file is one the job depends on, as luatex's -recorder
    // lists it (observed).
    with_engine(lua, |e| {
        if !e.files.watched.contains(&font.tex.path) {
            e.files.watched.push(font.tex.path.clone());
        }
    })?;
    let key = (Arc::as_ptr(&font) as usize, size < 0);
    if let Some(&id) = state.borrow().ids.get(&key) {
        return Ok(Value::Integer(i64::from(id)));
    }
    let known = state.borrow().legacy_design_size;
    let legacy = match known {
        Some(l) => l,
        None => with_engine(lua, legacy_luaotfload)?,
    };
    state.borrow_mut().legacy_design_size = Some(legacy);
    let id = with_engine(lua, |e| {
        let tex = &font.tex;
        let design_size = if legacy {
            retex_font::texfont::design_size(&font.file).round() as i32
        } else {
            tex.design_size
        };
        let mut params = vec![0; tex.params.len() + 1];
        for (i, p) in tex.params.iter().enumerate() {
            params[i + 1] = *p;
        }
        let mut chars = HashMap::with_capacity_and_hasher(
            tex.num_chars(),
            retex_engine::hash::FastHash::default(),
        );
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
        // luaotfload quotes a name with a space (observed in the font
        // table and so in \fontname), which LaTeX's font substitution
        // relies on: it reloads the font with `\font\x=\fontname\font`.
        let name = if tex.name.contains(' ') {
            format!("\"{}\"", tex.name).into_bytes()
        } else {
            tex.name.clone().into_bytes()
        };
        let info = FontInfo {
            name,
            size: tex.size,
            design_size,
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
            expansion: None,
            size_spec: i32::MIN,
            vf: None,
            vertical: false,
            frozen: false,
            amended: false,
            shaped_space: None,
            tounicode: None,
            math_chars: {
                let mc = tex.math_chars(&font.file);
                (!mc.is_empty()).then(|| Rc::new(convert_math_chars(mc)))
            },
            math_constants: tex.math.as_ref().map(|m| {
                Rc::new(
                    m.iter()
                        .map(|(k, v)| ((*k).to_owned(), v.to_sp()))
                        .collect(),
                )
            }),
        };
        e.register_font(info)
    })?;
    state.borrow_mut().ids.insert(key, id);
    Ok(Value::Integer(i64::from(id)))
}

/// Converts the font crate's math data to the engine's, rounding the
/// dimensions to scaled points.
fn convert_math_chars(
    mc: HashMap<u32, retex_font::texfont::MathChar>,
) -> HashMap<u32, retex_engine::fonts::MathCharInfo> {
    use retex_engine::fonts::{ExtPart, MathCharInfo};
    use retex_font::texfont::round_sp;
    let parts = |v: &Option<Vec<retex_font::texfont::MathPart>>| {
        v.as_ref().map(|ps| {
            ps.iter()
                .map(|p| ExtPart {
                    code: p.code,
                    start: retex_font::texfont::round_sp(p.start),
                    end: retex_font::texfont::round_sp(p.end),
                    advance: retex_font::texfont::round_sp(p.advance),
                    extender: p.extender.into(),
                })
                .collect::<Rc<[ExtPart]>>()
        })
    };
    mc.into_iter()
        .map(|(c, m)| {
            (
                c,
                MathCharInfo {
                    next: m.next,
                    top_accent: m.top_accent.map(retex_font::texfont::round_sp),
                    vert: parts(&m.vert),
                    horiz: parts(&m.horiz),
                    vert_italic: m.vert_italic.map(round_sp),
                    kerns: m.kerns.map(|k| {
                        Rc::new(k.map(|c| {
                            c.map(|c| retex_engine::fonts::MathKern {
                                heights: c.heights.iter().map(|&h| round_sp(h)).collect(),
                                values: c.values.iter().map(|&v| round_sp(v)).collect(),
                            })
                        }))
                    }),
                },
            )
        })
        .collect()
}

/// The OpenType font behind engine font `f`, if any.
pub fn loaded_font(e: &Engine, f: u32) -> Option<Arc<LoadedFont>> {
    let data = e.font(f).data.as_ref()?;
    data.0.downcast_ref::<Arc<LoadedFont>>().cloned()
}

pub use crate::otfnodes::process_list;

#[cfg(test)]
mod tests {
    #[test]
    fn lualibs_utf() {
        let lua = mlua::Lua::new();
        // LuaTeX's string.utfcharacters and string.utfvalues.
        lua.load(
            r#"function string.utfcharacters(s) return s:gmatch(utf8.charpattern) end
               function string.utfvalues(s)
                 local f = s:gmatch(utf8.charpattern)
                 return function() local c = f() if c then return utf8.codepoint(c) end end
               end"#,
        )
        .exec()
        .expect("string extras");
        let utf: mlua::Table = lua.load(super::UTF_LUA).eval().expect("utf");
        lua.globals().set("utf", utf).expect("set");
        let r: String = lua
            .load(
                r##"local o = {}
                   local function add(...) o[#o + 1] = table.concat({...}, ",") end
                   add(utf.char(65, 0x3B1), utf.byte("\u{3B1}b"), select("#", utf.byte("")))
                   add(utf.len("\u{3B1}b"), utf.sub("\u{3B1}\u{3B2}c", 2, 3),
                       utf.sub("\u{3B1}\u{3B2}c", 2), utf.sub("\u{3B1}\u{3B2}c", -1))
                   for c in utf.characters("a\u{3B1}") do add(c) end
                   for c in utf.values("a\u{3B1}") do add(c) end
                   add(utf.len("a\255b"), utf.len("\226\130"), utf.byte("\255"))
                   add(utf.byte("\u{65E5}\u{672C}b", 2), utf.byte("\u{65E5}\u{672C}b", 2, 3),
                       select("#", utf.byte("\u{65E5}\u{672C}b", 4)),
                       utf.byte("\u{65E5}\u{672C}b", -1), utf.byte("a\255b", 2))
                   return table.concat(o, "|")"##,
            )
            .eval()
            .expect("run");
        // Observed in lualatex.
        assert_eq!(
            r,
            "A\u{3B1},945,0|2,\u{3B2}c,\u{3B2}c,c|a|\u{3B1}|97|945|3,2,255|\
             26412,26412,0,98,255"
        );
    }
}
