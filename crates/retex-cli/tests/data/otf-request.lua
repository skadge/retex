-- luaotfload.parsers.font_request on requests of several kinds; writes
-- otf-request.out (one line per field). See otf-request.tex.
local out = io.open("otf-request.out", "w")
local function dump(prefix, v)
  if type(v) ~= "table" then
    out:write(prefix, " = ", type(v) == "string" and string.format("%q", v) or tostring(v), "\n")
    return
  end
  local keys = {}
  for k in pairs(v) do keys[#keys + 1] = k end
  table.sort(keys, function(a, b) return tostring(a) < tostring(b) end)
  out:write(prefix, " = table\n")
  for _, k in ipairs(keys) do dump(prefix .. "." .. tostring(k), v[k]) end
end
for _, s in ipairs{
  "file:HaranoAjiMincho-Regular.otf:-kern;jfm=ujis",
  "file:HaranoAjiMincho-Regular.otf:-kern;jfm=ujis;down=3pt",
  "HaranoAjiMincho-Regular:jfm=ujis;+vert;-vrt2;ltjksp=false",
  "name:Harano Aji Mincho/B:script=latn;language=dflt;+liga;color=FF0000",
  "[lmroman10-regular]:+tlig;",
  "{file:foo.otf:jfm={ujis/{a,b}}}",
  "psft:Ryumin-Light:jfm=ujis",
  "foo at 10pt",
  "cmr10",
  "file:foo.otf(2):mode=harf;+kern",
  "foo:a=1;b=true;c=false;+d;-e;f=x,y",
  "file:foo.otf/I:+smcp",
  "",
} do
  dump("[" .. s .. "]", lpeg.match(luaotfload.parsers.font_request, s))
end
out:close()
