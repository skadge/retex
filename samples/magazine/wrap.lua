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

-- A slope cutting into the end of the lines: the edge is at w at depth
-- k0*b and moves left by `slope` for each further b of depth; each line
-- ends where the edge is at the bottom of its band.
function wrap.slant(w, b, k0, slope, n)
  local spec = {}
  for k = 0, n - 1 do
    spec[#spec + 1] = { 0, w - math.max(k + 1 - k0, 0) * slope }
  end
  emit(spec)
end

return wrap
