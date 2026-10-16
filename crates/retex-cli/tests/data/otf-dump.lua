-- Appends the contents of box 0 to <jobname>.shaped, one line per call:
-- glyphs as characters, kerns as [sp], glue as _, discretionaries as
-- {pre|post|replace}.
local function walk(h, out)
  for x in node.traverse(h) do
    if x.id == node.id('glyph') then out[#out+1] = utf8.char(x.char)
    elseif x.id == node.id('kern') then out[#out+1] = '[' .. x.kern .. ']'
    elseif x.id == node.id('glue') then out[#out+1] = '_'
    elseif x.id == node.id('disc') then
      out[#out+1] = '{'; walk(x.pre, out); out[#out+1] = '|'
      walk(x.post, out); out[#out+1] = '|'; walk(x.replace, out); out[#out+1] = '}'
    end
  end
end
function dumpbox()
  local out = {}
  walk(tex.box[0].head, out)
  local f = io.open(tex.jobname .. '.shaped', 'a')
  f:write(table.concat(out), '\n')
  f:close()
end
