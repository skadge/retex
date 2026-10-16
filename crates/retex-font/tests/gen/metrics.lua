-- Helper for metrics.tex: emits TeX code that writes the metrics of the
-- current font \x, as seen from TeX (\fontcharwd etc.), to \metricsout.
--
-- Output format (one record per line, integers in scaled points):
--   F <file> <size>   (size in sp, or -s for "scaled s")
--   N <\fontname>
--   P <fontdimen1> ... <fontdimen7> <hyphenchar> <skewchar>
--   C <code> <glyph-index> <wd> <ht> <dp> <ic>
function dumpfont(request, size)
  local id = font.id("x")
  local f = font.getfont(id)
  local codes = {}
  for c, _ in pairs(f.characters) do codes[#codes + 1] = c end
  table.sort(codes)
  local w = "\\immediate\\write\\metricsout"
  local out = {}
  out[#out + 1] = w .. "{F " .. request .. " " .. size .. "}"
  out[#out + 1] = w .. "{N \\fontname\\x}"
  local p = w .. "{P"
  for i = 1, 7 do p = p .. "\\space\\number\\fontdimen" .. i .. "\\x" end
  p = p .. "\\space\\number\\hyphenchar\\x\\space\\number\\skewchar\\x}"
  out[#out + 1] = p
  for _, c in ipairs(codes) do
    local ch = f.characters[c]
    out[#out + 1] = w .. "{C " .. c .. " " .. (ch.index or -1)
      .. " \\number\\fontcharwd\\x " .. c
      .. " \\space\\number\\fontcharht\\x " .. c
      .. " \\space\\number\\fontchardp\\x " .. c
      .. " \\space\\number\\fontcharic\\x " .. c .. "}"
  end
  tex.print(out)
end
