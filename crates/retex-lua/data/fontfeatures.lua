-- Font features defined in Lua, as those of luatexko: the manipulators of
-- the features a font request asks for change the font's table, from which
-- the font then takes its dimensions, protrusion, expansion and packets.
-- Returns the function to call for a new font. The `initializers` and
-- `processors` of a feature are not supported.
local native = ...
fonts.constructors = fonts.constructors or {}
fonts.constructors.features = fonts.constructors.features or {}
local otf = fonts.constructors.features.otf or {}
fonts.constructors.features.otf = otf

local registered, seen = {}, {}
otf.register = otf.register or function(spec)
  if type(spec) == "table" and type(spec.name) == "string" then
    registered[#registered + 1] = spec
  end
end
fonts.handlers.otf.features = fonts.handlers.otf.features or {}
fonts.handlers.otf.features.register = fonts.handlers.otf.features.register or otf.register

-- The values of lualatex's tables (observed).
local protrusion = { factor = 1, left = 1, right = 1, [0x2013] = { 0, 0.5 }, [0x2014] = { 0, 0.33 } }
for _, c in ipairs { 0x2C, 0x2D, 0x2E, 0x3A, 0x3B, 0x60C, 0x61B, 0x6D4, 0x3001, 0x3002 } do
  protrusion[c] = { 0, 1 }
end
local expansion = { factor = 1, stretch = 2, shrink = 2, step = 0.5 }
for c in ("23689BCEFHKMNPRSUWZabcdeghkmnopqsuwz"):gmatch "." do
  expansion[c:byte()] = 0.7
end
for c in ("ADGOQ"):gmatch "." do
  expansion[c:byte()] = 0.5
end
fonts.protrusions = fonts.protrusions or { setups = { default = protrusion } }
fonts.expansions = fonts.expansions or { setups = { default = expansion } }

local function protrude(fontdata, _, value)
  local setup = fonts.protrusions.setups[value]
  if not setup then return end
  local quad = fontdata.parameters.quad
  local factor, left, right = setup.factor or 1, setup.left or 1, setup.right or 1
  for c, t in pairs(fontdata.characters) do
    local lr = setup[c]
    if lr then
      local w = t.width / quad * 1000 * factor
      if lr[1] and lr[1] ~= 0 then t.left_protruding = w * lr[1] * left end
      if lr[2] and lr[2] ~= 0 then t.right_protruding = w * lr[2] * right end
    end
  end
end
otf.register { name = "protrusion", manipulators = { base = protrude, node = protrude } }

local function expand(fontdata, _, value)
  local setup = fonts.expansions.setups[value]
  if not setup then return end
  fontdata.stretch = (setup.stretch or 2) * 10
  fontdata.shrink = (setup.shrink or 2) * 10
  fontdata.step = (setup.step or 0.5) * 10
  local factor = setup.factor or 1
  for c, t in pairs(fontdata.characters) do
    local v = setup[c]
    if type(v) == "number" then t.expansion_factor = v * 1000 * factor end
  end
end
otf.register { name = "expansion", manipulators = { base = expand, node = expand } }

-- The part of a mode=harf font's `hb` table that needs no HarfBuzz object:
-- luatexko tells these fonts by it, and sets `space`, the width of the space
-- that spaces keep when HarfBuzz gives them that width.
local function hb_table(fontdata)
  local scale = fontdata.size / fontdata.units
  return { scale = scale, hscale = fontdata.units, vscale = fontdata.units,
    space = fontdata.parameters.space, shared = {} }
end

-- What the functions of mode=harf do where they fail without HarfBuzz's
-- objects: luatexko's `features` measures the space, the others are those
-- of node mode, for a table without `hb`.
local function replace_plug(spec, fontdata, hb, id, value)
  if spec.name == "features" then
    local features = fontdata.shared.features
    if value == "harf" and features.script == "hang" and not features.vertical then
      local width = native.harf_space(id)
      if width then
        hb.space, fontdata.parameters.space = width, width
      end
    end
  elseif spec.manipulators.node then
    local kept = fontdata.hb
    fontdata.hb = nil
    spec.manipulators.node(fontdata, spec.name, value)
    -- luatexko shapes and places the glyphs of these two fonts by `hb`.
    if spec.name ~= "vertical" and spec.name ~= "slant" then fontdata.hb = kept end
  end
end

local builtin = #registered

return function(request, id)
  if seen[id] then return end
  seen[id] = true
  local options = request:match "^[^:]*:[^:]*:(.*)" or request:match ":(.*)" or ""
  options = options:lower()
  local harf = #registered > builtin and options:find("mode=harf", 1, true)
  local fontdata, hb
  for _, spec in ipairs(registered) do
    local m = spec.manipulators
    if m and (harf or spec.default or options:find(spec.name, 1, true)) then
      if not fontdata then
        fontdata = font.getfont(id)
        if not (fontdata.shared and fontdata.shared.features) then return end
        hb = hb_table(fontdata)
        if harf then fontdata.hb = hb end
      end
      local features = fontdata.shared.features
      local value = features[spec.name]
      if value == nil then
        value = spec.default
        features[spec.name] = value
      end
      local mode = fontdata.properties.mode
      local f = m[mode]
      if value and f then
        if mode ~= "plug" then
          f(fontdata, spec.name, value)
        elseif not pcall(f, fontdata, spec.name, value) then
          replace_plug(spec, fontdata, hb, id, value)
        end
      end
    end
  end
  if fontdata then native.update_font(fontdata, id, harf and hb.space or nil) end
end
