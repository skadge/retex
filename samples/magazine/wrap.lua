-- Paragraph shapes for magazine.tex: \parshape specifications that keep
-- the lines of a paragraph clear of a shape drawn next to them.
--
-- Lengths are in points. Line k (from 0) of a paragraph is taken to fill
-- the band from k*b to (k+1)*b below the paragraph's top, b being the
-- baseline skip; a line is shortened (or indented) so that the whole band
-- stays `pad` away from the shape.

local wrap = {}

local function emit(spec)
  local parts = {}
  for i, s in ipairs(spec) do
    parts[i] = string.format("%.2fpt %.2fpt", s[1], s[2])
  end
  tex.sprint(string.format("\\parshape %d %s ", #spec, table.concat(parts, " ")))
end

-- A circle of radius r centred at (cx, cy), cy measured down from the
-- top of the paragraph, in a column of width w: on side "right" the
-- circle cuts into the end of the lines, on side "left" into their start.
-- The first `caplines` lines also start `capw` in, for a drop cap.
function wrap.circle(w, b, cx, cy, r, pad, side, n, capw, caplines)
  local spec = {}
  local R = r + pad
  for k = 0, n - 1 do
    local top, bot = k * b, (k + 1) * b
    local dy = 0
    if cy < top then
      dy = top - cy
    elseif cy > bot then
      dy = cy - bot
    end
    local indent, len = 0, w
    if dy < R then
      local half = math.sqrt(R * R - dy * dy)
      if side == "right" then
        len = math.max(math.min(w, cx - half), 0)
      else
        indent = math.min(math.max(cx + half, 0), w)
        len = w - indent
      end
    end
    if capw and k < caplines then
      indent, len = indent + capw, len - capw
    end
    spec[#spec + 1] = { indent, len }
  end
  emit(spec)
end

-- The outline of a shape in an SVG file: the path with the given id,
-- made of straight segments (the commands M, L, H, V and Z, absolute or
-- relative), as a list of edges in the units of the file's viewBox.
local function read_outline(name, id)
  local f = assert(io.open(name, "rb"))
  local svg = f:read("a")
  f:close()
  local vb = svg:match('viewBox="([^"]*)"')
  local nums = {}
  for v in (vb or ""):gmatch("[-%d.]+") do nums[#nums + 1] = tonumber(v) end
  assert(#nums == 4, name .. " has no viewBox")
  local tag = svg:match('<path[^>]-id="' .. id .. '"[^>]*>')
  assert(tag, name .. " has no path with id " .. id)
  local d = assert(tag:match(' d="([^"]*)"'), "the path " .. id .. " has no data")
  local edges, x, y, sx, sy, cmd = {}, 0, 0, 0, 0, nil
  local tokens = {}
  for c, args in d:gmatch("([A-Za-z])([^A-Za-z]*)") do
    local a = {}
    for v in args:gmatch("[-+]?[%d.]+[eE]?[-+]?%d*") do a[#a + 1] = tonumber(v) end
    tokens[#tokens + 1] = { c, a }
  end
  local function line_to(nx, ny)
    edges[#edges + 1] = { x, y, nx, ny }
    x, y = nx, ny
  end
  for _, t in ipairs(tokens) do
    local c, a = t[1], t[2]
    local rel = c == c:lower()
    c = c:upper()
    if c == "Z" then
      line_to(sx, sy)
    elseif c == "M" or c == "L" then
      for i = 1, #a, 2 do
        local nx, ny = a[i], a[i + 1]
        if rel then nx, ny = x + nx, y + ny end
        if c == "M" and i == 1 then
          x, y, sx, sy = nx, ny, nx, ny
        else
          line_to(nx, ny)
        end
      end
    elseif c == "H" then
      for _, v in ipairs(a) do line_to(rel and x + v or v, y) end
    elseif c == "V" then
      for _, v in ipairs(a) do line_to(x, rel and y + v or v) end
    else
      error("the path " .. id .. " has a curve (" .. c .. "); only straight segments are read")
    end
  end
  return { x = nums[1], y = nums[2], w = nums[3], h = nums[4], edges = edges }
end

-- The leftmost point of the outline between the heights y0 and y1, or nil.
local function leftmost(edges, y0, y1)
  local best
  for _, e in ipairs(edges) do
    local ax, ay, bx, by = e[1], e[2], e[3], e[4]
    if not ((ay < y0 and by < y0) or (ay > y1 and by > y1)) then
      local xs
      if ay == by then
        xs = math.min(ax, bx)
      else
        -- the part of the edge inside the band
        local t0 = (math.max(math.min(ay, by), y0) - ay) / (by - ay)
        local t1 = (math.min(math.max(ay, by), y1) - ay) / (by - ay)
        xs = math.min(ax + t0 * (bx - ax), ax + t1 * (bx - ax))
      end
      if not best or xs < best then best = xs end
    end
  end
  return best
end

-- A drawing in an SVG file, its viewBox drawn iw by ih with its top left
-- corner at (x0, y0) from the paragraph's top left (y down), on the right
-- of the lines: each line ends `pad` before the leftmost point of the
-- outline (the path `id` of the file) in the band of the line, widened by
-- pad above and below.
function wrap.svg(w, b, file, id, x0, y0, iw, ih, pad, n)
  local o = read_outline(file, id)
  local spec = {}
  for k = 0, n - 1 do
    local top, bot = k * b - pad - y0, (k + 1) * b + pad - y0
    local left = leftmost(o.edges, o.y + top / ih * o.h, o.y + bot / ih * o.h)
    local len = w
    if left then
      len = math.max(math.min(w, x0 + (left - o.x) / o.w * iw - pad), 0)
    end
    spec[#spec + 1] = { 0, len }
  end
  emit(spec)
end

return wrap
