-- The characters and parameters of OpenType fonts' Lua tables, as
-- luaotfload has them (unrounded metrics, italic corrections, unicode and
-- tounicode); writes otf-chars.out. See otf-chars.tex.
local out = io.open("otf-chars.out", "w")
local function fmt(v)
  if type(v) == "table" then return "{" .. table.concat(v, ",") .. "}" end
  if math.type(v) == "float" then return string.format("%.4f", v) end
  return tostring(v)
end
for _, name in ipairs{"it", "rm"} do
  local f = font.getfont(font.id(name))
  out:write(name, " same table ", tostring(font.getfont(font.id(name)) == f), "\n")
  for _, k in ipairs{"quad", "space", "space_stretch", "space_shrink", "x_height", "slant",
      "extra_space", "ascender", "descender", "units", "size"} do
    out:write(name, " parameters.", k, " = ", fmt(f.parameters[k]), "\n")
  end
  for _, c in ipairs{65, 102, 103, 106, 0xFB01, 0x2014, 32, 46} do
    local ch = f.characters[c]
    if ch then
      local keys = {}
      for k in pairs(ch) do keys[#keys + 1] = k end
      table.sort(keys)
      local parts = {}
      for _, k in ipairs(keys) do parts[#parts + 1] = k .. "=" .. fmt(ch[k]) end
      out:write(name, " ", c, " ", table.concat(parts, " "), "\n")
    end
  end
end
out:close()
