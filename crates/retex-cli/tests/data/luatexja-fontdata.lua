-- The fontloader's tables of Harano Aji Mincho as luatexja reads them
-- from font.getfont: writes luatexja-fontdata.out, digests of the large
-- tables and some fields. See luatexja-fontdata.tex.
local out = io.open("luatexja-fontdata.out", "w")
local function W(...) out:write(table.concat({...}, " "), "\n") end
local id = font.id("jx")
local f = font.getfont(id)
W("same table", tostring(font.getfont(id) == f), tostring(fonts.hashes.identifiers[id] == f))
for _, k in ipairs{"units", "encodingbytes", "embedding", "tounicode", "format", "psname",
    "fontname", "type", "direction", "identity", "writingmode", "nomath"} do
  W(k, tostring(f[k]))
end
for _, k in ipairs{"embedding", "language", "mode", "name", "script"} do
  W("properties." .. k, tostring(f.properties[k]))
end
for _, k in ipairs{"jfm", "kern", "liga", "notdef", "mode", "script", "language", "itlc"} do
  W("shared.features." .. k, tostring(f.shared.features[k]))
end
local m = f.shared.rawdata.metadata
for _, k in ipairs{"ascender", "descender", "defaultvheight", "units", "fontname", "fullname",
    "familyname", "version", "capheight", "xheight"} do
  W("metadata." .. k, tostring(m[k]))
end
local c = f.resources.cidinfo
W("cidinfo", c.registry, c.ordering, tostring(c.supplement))
W("rawdata.resources", tostring(f.shared.rawdata.resources == f.resources))
local function fl(x)
  if type(x) == "table" then return "{" .. table.concat(x, ",") .. "}" end
  return x == nil and "-" or tostring(x)
end
-- Descriptions of the glyphs of the file (the unicode of private codes
-- left out).
local nglyphs = f.shared.rawdata.nofglyphs
local d = f.shared.rawdata.descriptions
local codes, lines = {}, {}
for code, v in pairs(d) do
  if v.index < nglyphs then codes[#codes + 1] = code end
end
table.sort(codes)
for _, code in ipairs(codes) do
  local v = d[code]
  lines[#lines + 1] = table.concat({code, v.index, v.width, fl(v.height), fl(v.depth),
    fl(v.tsb), fl(v.vheight), v.boundingbox and table.concat(v.boundingbox, ",") or "-",
    fl(v.class), code < 0xF0000 and fl(v.unicode) or ""}, " ")
end
W("descriptions", #codes, md5.sumhexa(table.concat(lines, "\n")))
-- The single substitutions, by lookup, and the other lookups' types.
local seq = {}
for _, s in ipairs(f.resources.sequences) do
  if s.name:match("^s_s_") then
    local feats = {}
    for ft, scripts in pairs(s.features) do
      for sc, langs in pairs(scripts) do
        for l in pairs(langs) do feats[#feats + 1] = ft .. ":" .. sc .. ":" .. l end
      end
    end
    table.sort(feats)
    local cov = {}
    if s.type == "gsub_single" then
      local keys = {}
      for a in pairs(s.steps[1].coverage) do keys[#keys + 1] = a end
      table.sort(keys)
      for _, a in ipairs(keys) do cov[#cov + 1] = a .. ">" .. s.steps[1].coverage[a] end
    end
    seq[#seq + 1] = s.name .. " " .. s.type .. " " .. s.order[1] .. " " .. table.concat(feats, ",")
      .. " " .. table.concat(cov, " ")
  end
end
W("sequences", #seq, md5.sumhexa(table.concat(seq, "\n")))
local function digest(t, deep)
  local keys, parts = {}, {}
  for k in pairs(t) do keys[#keys + 1] = k end
  table.sort(keys)
  for _, k in ipairs(keys) do
    local v = t[k]
    if type(v) == "table" then
      local ks = {}
      for a, b in pairs(v) do ks[#ks + 1] = a .. ">" .. tostring(b) end
      table.sort(ks)
      parts[#parts + 1] = k .. ":" .. table.concat(ks, ",")
    else
      parts[#parts + 1] = k .. ":" .. tostring(v)
    end
  end
  return #keys .. " " .. md5.sumhexa(table.concat(parts, "\n"))
end
W("duplicates", digest(f.resources.duplicates))
W("variants", digest(f.resources.variants))
W("marks", digest(f.resources.marks))
-- (luaotfload's own features left out)
local own = { collapse = true, rot13 = true, tlig = true, tquo = true, trep = true }
local gs = {}
for ft in pairs(f.resources.features.gsub) do if not own[ft] then gs[#gs + 1] = ft end end
table.sort(gs)
W("gsub features", table.concat(gs, " "))
local vert = f.resources.features.gsub.vert
local vs = {}
for sc, langs in pairs(vert) do for l in pairs(langs) do vs[#vs + 1] = sc .. ":" .. l end end
table.sort(vs)
W("vert", table.concat(vs, " "))
out:close()
