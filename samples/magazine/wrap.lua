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

-- The alpha channel of a picture, as a binary PGM (P5) file: width,
-- height and one byte a pixel, row by row from the top.
local function read_pgm(name)
  local f = assert(io.open(name, "rb"))
  local data = f:read("a")
  f:close()
  local fields, pos = {}, 3
  assert(data:sub(1, 2) == "P5", name .. " is not a binary PGM file")
  while #fields < 3 do
    local s, e = data:find("^%s+", pos)
    if s then pos = e + 1 end
    if data:sub(pos, pos) == "#" then
      pos = data:find("\n", pos) + 1
    else
      local num = data:match("^%d+", pos)
      fields[#fields + 1] = tonumber(num)
      pos = pos + #num
    end
  end
  return { w = fields[1], h = fields[2], data = data, start = pos + 1 }
end

-- A picture with transparent parts, drawn iw by ih with its top left
-- corner at (x0, y0) from the paragraph's top left (y down), on the right
-- of the lines: each line ends `pad` before the leftmost pixel of the
-- picture that is at least half opaque in the band of the line (widened
-- by pad above and below). `alpha` is the picture's alpha channel as a
-- PGM file, at any resolution.
function wrap.image(w, b, alpha, x0, y0, iw, ih, pad, n)
  local img = read_pgm(alpha)
  local spec = {}
  for k = 0, n - 1 do
    local top, bot = k * b - pad - y0, (k + 1) * b + pad - y0
    local r0 = math.max(math.floor(top / ih * img.h), 0)
    local r1 = math.min(math.ceil(bot / ih * img.h), img.h) - 1
    local left = img.w
    for r = r0, r1 do
      local row = img.start + r * img.w
      for c = 0, left - 1 do
        if img.data:byte(row + c) >= 128 then
          left = c
          break
        end
      end
    end
    local len = w
    if left < img.w then
      len = math.max(math.min(w, x0 + left / img.w * iw - pad), 0)
    end
    spec[#spec + 1] = { 0, len }
  end
  emit(spec)
end

return wrap
