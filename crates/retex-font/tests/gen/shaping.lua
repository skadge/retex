-- Helper for shaping.tex: writes the node list of box 0 (after
-- luaotfload's node processing) to shaping.txt, one line per test:
--   T <file> <size-sp> <features> | <input as code points> | <items>
-- where items are space-separated:
--   g<code>[=<c1>+<c2>...]   a glyph (with ligature components)
--   k<sp>                    a font kern
--   _                        glue (word space)
--   ?<id>                    any other node
local out = io.open("shaping.txt", "a")

local function components(n, acc)
  local c = n.components
  while c do
    if c.id == node.id("glyph") then
      if c.components then components(c, acc) else acc[#acc + 1] = c.char end
    end
    c = c.next
  end
  return acc
end

function dumpbox(file, size, features, input)
  local items = {}
  local n = tex.box[0].head
  while n do
    if n.id == node.id("glyph") then
      local s = "g" .. n.char
      if n.components then
        s = s .. "=" .. table.concat(components(n, {}), "+")
      end
      if n.xoffset ~= 0 or n.yoffset ~= 0 then
        s = s .. "@" .. n.xoffset .. "," .. n.yoffset
      end
      items[#items + 1] = s
    elseif n.id == node.id("kern") then
      items[#items + 1] = "k" .. n.kern
    elseif n.id == node.id("glue") then
      items[#items + 1] = "_"
    else
      items[#items + 1] = "?" .. n.id
    end
    n = n.next
  end
  local codes = {}
  for _, c in utf8.codes(input) do codes[#codes + 1] = c end
  out:write("T ", file, " ", size, " ", features, " | ", table.concat(codes, " "),
    " | ", table.concat(items, " "), "\n")
  out:flush()
end
