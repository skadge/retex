-- Walk a shipped-out box and print absolute glyph/rule positions in sp
-- (x right, y up from the bottom-left page corner), following the glue
-- rounding rules of tex.web sections 625 and 634.
local GLYPH, HLIST, VLIST, RULE, KERN, GLUE, MATH, DISC =
  node.id("glyph"), node.id("hlist"), node.id("vlist"), node.id("rule"),
  node.id("kern"), node.id("glue"), node.id("math"), node.id("disc")
local out = {}
local pageheight
local seen = {}

local function round(x) if x >= 0 then return math.floor(x + 0.5) else return -math.floor(-x + 0.5) end end

local function gluestate(box)
  return { set = box.glue_set, sign = box.glue_sign, order = box.glue_order, cur_glue = 0.0, cur_g = 0 }
end

local function glue_amount(st, g)
  local w = g.width
  if st.sign == 1 then
    if g.stretch_order == st.order then
      st.cur_glue = st.cur_glue + g.stretch
      local t = st.set * st.cur_glue
      if t > 1e9 then t = 1e9 elseif t < -1e9 then t = -1e9 end
      local cg = round(t)
      w = w + cg - st.cur_g
      st.cur_g = cg
    end
  elseif st.sign == 2 then
    if g.shrink_order == st.order then
      st.cur_glue = st.cur_glue - g.shrink
      local t = st.set * st.cur_glue
      if t > 1e9 then t = 1e9 elseif t < -1e9 then t = -1e9 end
      local cg = round(t)
      w = w + cg - st.cur_g
      st.cur_g = cg
    end
  end
  return w
end

local walkh, walkv

walkh = function(box, h, v)
  local st = gluestate(box)
  local x = h
  local function run(head)
    for n in node.traverse(head) do
      if n.id == GLYPH then
        local f = font.getfont(n.font)
        if not seen[n.font] then
          seen[n.font] = true
          out[#out + 1] = string.format("font id=%d size=%d file=%s psname=%s", n.font, f.size, f.filename, f.psname or "?")
        end
        local c = f.characters[n.char]
        out[#out + 1] = string.format("glyph font=%d cid=%d x=%d y=%d", n.font, c.index or n.char, x, pageheight - v)
        x = x + n.width
      elseif n.id == HLIST then
        walkh(n, x, v + n.shift); x = x + n.width
      elseif n.id == VLIST then
        walkv(n, x, v + n.shift); x = x + n.width
      elseif n.id == RULE then
        local ht = n.height; local dp = n.depth
        if ht == -1073741824 then ht = box.height end
        if dp == -1073741824 then dp = box.depth end
        out[#out + 1] = string.format("rule x=%d y=%d w=%d h=%d", x, pageheight - v - dp, n.width, ht + dp)
        x = x + n.width
      elseif n.id == KERN then
        x = x + n.kern
      elseif n.id == GLUE then
        x = x + glue_amount(st, n)
      elseif n.id == MATH then
        x = x + n.surround
      elseif n.id == DISC then
        run(n.replace)
      end
    end
  end
  run(box.head)
end

walkv = function(box, h, v)
  local st = gluestate(box)
  local y = v - box.height
  for n in node.traverse(box.head) do
    if n.id == HLIST then
      y = y + n.height; walkh(n, h + n.shift, y); y = y + n.depth
    elseif n.id == VLIST then
      y = y + n.height; walkv(n, h + n.shift, y); y = y + n.depth
    elseif n.id == RULE then
      local wd = n.width
      if wd == -1073741824 then wd = box.width end
      y = y + n.height + n.depth
      out[#out + 1] = string.format("rule x=%d y=%d w=%d h=%d", h, pageheight - y, wd, n.height + n.depth)
    elseif n.id == KERN then
      y = y + n.kern
    elseif n.id == GLUE then
      y = y + glue_amount(st, n)
    end
  end
end

luatexbase.add_to_callback("pre_shipout_filter", function(head)
  pageheight = tex.pageheight
  local one_in = 4736286 -- 1in as TeX scans it
  out[#out + 1] = string.format("page w=%d h=%d", tex.pagewidth, tex.pageheight)
  local h = one_in + tex.hoffset
  local v = one_in + tex.voffset + head.height
  if head.id == VLIST then walkv(head, h, v) else walkh(head, h, v) end
  local f = io.open(tex.jobname .. ".pos", "a")
  f:write(table.concat(out, "\n"), "\n")
  f:close()
  out = {}
  return true
end, "walker")
