-- Writes the box of each accent case of otf-accents.tex as one line:
-- boxes (width, height, depth, shift, glue set times 1000), glyphs, glue
-- and kerns.
local out_file = io.open(tex.jobname .. ".acc", "w")
local HLIST, VLIST = node.id("hlist"), node.id("vlist")
local GLYPH, GLUE, KERN = node.id("glyph"), node.id("glue"), node.id("kern")
local function dump(h, out)
  for n in node.traverse(h) do
    if n.id == HLIST or n.id == VLIST then
      out[#out + 1] = string.format("%s(%d,%d,%d,%d,%d)[", n.id == HLIST and "h" or "v",
        n.width, n.height, n.depth, n.shift, math.floor(n.glue_set * 1000 + 0.5))
      dump(n.list, out)
      out[#out + 1] = "]"
    elseif n.id == GLYPH then
      out[#out + 1] = string.format("g%X", n.char)
    elseif n.id == GLUE then
      out[#out + 1] = string.format("s%d+%d", n.width, n.stretch)
    elseif n.id == KERN then
      out[#out + 1] = string.format("k%d", n.kern)
    end
  end
end
function accdump()
  local out = {}
  dump(tex.box[0].list, out)
  out_file:write(table.concat(out, " "), "\n")
end
function accclose() out_file:close() end
