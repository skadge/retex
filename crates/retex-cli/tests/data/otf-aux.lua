-- Calls luaotfload.aux functions on the fonts \lib, \lm, \mth and \cm and
-- writes what they return to <jobname>.auxout (see tests/otf.rs).
local out = io.open(tex.jobname .. '.auxout', 'w')
local function p(...)
  local r = table.pack(...)
  local t = {}
  for i = 1, r.n do t[i] = tostring(r[i]) end
  out:write(r.n, ': ', table.concat(t, ', '), '\n')
end
local A = luaotfload.aux
for _, name in ipairs{'lib', 'lm', 'mth', 'cm'} do
  local id = font.id(name)
  out:write('== ', name, '\n')
  for _, s in ipairs{'latn', 'LATN', 'dflt', 'DFLT', 'cyrl', 'grek', 'math', 'xxxx', ''} do
    out:write('script ', s, ' -> ') p(A.provides_script(id, s))
  end
  for _, sl in ipairs{{'latn','dflt'}, {'latn','DFLT'}, {'latn','deu'}, {'latn','DEU'},
      {'latn', 'TRK'}, {'latn','xxx'}, {'cyrl','dflt'}, {'DFLT','dflt'}, {'math','dflt'},
      {'latn','ROM'}} do
    out:write('lang ', sl[1], '/', sl[2], ' -> ') p(A.provides_language(id, sl[1], sl[2]))
  end
  for _, f in ipairs{'liga', 'LIGA', 'kern', 'smcp', 'onum', 'lnum', 'ss01', 'ssty', 'tlig',
      'mark', 'locl', 'case', '+liga', '-smcp', '+-liga', '+xxxx'} do
    for _, sl in ipairs{{'latn', 'dflt'}, {'DFLT', 'dflt'}, {'latn', 'DEU'}, {'math', 'dflt'}} do
      out:write('feat ', sl[1], '/', sl[2], ' ', f, ' -> ') p(A.provides_feature(id, sl[1], sl[2], f))
    end
  end
  for _, d in ipairs{'AxisHeight', 'axisheight', 'ScriptPercentScaleDown', 'MinConnectorOverlap',
      'RadicalKernAfterDegree', 'FractionDelimiterSize', 'xxx'} do
    out:write('mathdim ', d, ' -> ') p(A.get_math_dimension(id, d))
    out:write('mathdim by name ', d, ' -> ') p(A.get_math_dimension(name, d))
  end
  out:write('has_glyph 65 -> ') p(A.font_has_glyph(id, 65))
  out:write('has_glyph 0x2603 -> ') p(A.font_has_glyph(id, 0x2603))
  out:write('slot_of_name f_i -> ') p(A.slot_of_name(id, 'f_i'))
  out:write('slot_of_name fi -> ') p(A.slot_of_name(id, 'fi'))
  out:write('gid_of_name A -> ') p(A.gid_of_name(id, 'A'))
  -- The fontloader's metadata (gregoriotex checks its fonts' versions).
  local sh = font.getfont(id).shared
  local md = sh and sh.rawdata and sh.rawdata.metadata
  for _, k in ipairs{'version', 'fontname', 'fullname', 'familyname'} do
    out:write('metadata ', k, ' -> ') p(md and md[k])
  end
end
out:write('bad id script -> ') p(A.provides_script(9999, 'latn'))
out:write('bad id feat -> ') p(A.provides_feature(9999, 'latn', 'dflt', 'liga'))
local ls = luaotfload.letterspace
out:write('letterspace ', tostring(ls.keepligature), ' ', tostring(ls.keeptogether), ' ',
  tostring(ls.keepwordspacing), ' version ', tostring(luaotfload.version), '\n')
out:write('fonts.names.set_location_precedence ', type(fonts.names.set_location_precedence), '\n')
out:close()
