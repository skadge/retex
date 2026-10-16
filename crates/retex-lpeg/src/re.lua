-- The re module: LPeg patterns from a regex-like syntax.
--
-- Written for retex from the syntax described in the LPeg documentation
-- ("LPeg.re - Regex syntax for LPEG"), with the operators of LPeg 1.0
-- (`~>` is a fold capture; there is no accumulator in LPeg 1.0).
--
-- Argument: the lpeg table. Returns the module table.
local lpeg = ...
local P, R, S, V = lpeg.P, lpeg.R, lpeg.S, lpeg.V
local C, Cb, Cc, Cf, Cg, Cmt, Cp, Cs, Ct, Carg =
  lpeg.C, lpeg.Cb, lpeg.Cc, lpeg.Cf, lpeg.Cg, lpeg.Cmt, lpeg.Cp, lpeg.Cs, lpeg.Ct, lpeg.Carg
local error, ipairs, pairs, setmetatable, tonumber, type =
  error, ipairs, pairs, setmetatable, tonumber, type

local any = P(1)

-- Pre-defined classes (%a, %d, ... and their complements, %nl, and the
-- full names from lpeg.locale).
local predef = {}

local function updatelocale()
  local l = lpeg.locale()
  for k in pairs(predef) do predef[k] = nil end
  predef.nl = P"\n"
  predef.a = l.alpha
  predef.c = l.cntrl
  predef.d = l.digit
  predef.g = l.graph
  predef.l = l.lower
  predef.p = l.punct
  predef.s = l.space
  predef.u = l.upper
  predef.w = l.alnum
  predef.x = l.xdigit
  for _, c in ipairs { "a", "c", "d", "g", "l", "p", "s", "u", "w", "x" } do
    predef[c:upper()] = any - predef[c]
  end
  for k, v in pairs(l) do predef[k] = v end
end
updatelocale()

local function getdef(defs, id)
  local c = defs and defs[id]
  if c == nil then c = predef[id] end
  if c == nil then error("undefined name: " .. id, 0) end
  return c
end

local function patt_error(s, i)
  local near = s:sub(i, i + 19)
  error("pattern error near '" .. near .. "'", 0)
end

-- `=name` matches the same text as the last group named `name`.
local function equalcap(s, i, c)
  if type(c) ~= "string" then return nil end
  local e = #c + i
  if s:sub(i, e - 1) == c then return e end
  return nil
end

local function add(a, b) return a + b end
local function mul(a, b) return a * b end

-- Spaces and comments.
local Sp = (S" \t\n\r\f\v" + "--" * (any - "\n")^0)^0
local name = C(R("AZ", "az", "__") * R("AZ", "az", "__", "09")^0)
local arrow = Sp * "<-"
local num = C(R"09"^1) * Sp / tonumber
local str = "'" * C((any - "'")^0) * "'" + '"' * C((any - '"')^0) * '"'
local defined = "%" * Carg(1) * name / getdef

local range = C(any) * "-" * C(any - "]") / function(a, b) return R(a .. b) end
local item = defined + range + C(any) / P
local class = "[" * C(P"^"^-1) * Cf(item * (-P"]" * item)^0, add) * "]"
  / function(neg, p) if neg == "^" then return any - p else return p end end

local function repeated(p, sign, n)
  n = tonumber(n)
  if sign == "+" then return p^n
  elseif sign == "-" then return p^-n
  end
  local r = P(true)
  for _ = 1, n do r = r * p end
  return r
end

local function suffix(p, tag, a, b)
  if tag == "+" then return p^1
  elseif tag == "*" then return p^0
  elseif tag == "?" then return p^-1
  elseif tag == "^" then return repeated(p, a, b)
  elseif tag == "->" then return p / a
  elseif tag == "->{}" then return Ct(p)
  elseif tag == "=>" then return Cmt(p, a)
  elseif tag == "~>" then return Cf(p, a)
  end
end

local function grammar(defs)
  local g = { defs[1][1] }
  for _, d in ipairs(defs) do
    if g[d[1]] then error("'" .. d[1] .. "' already defined as a rule", 0) end
    g[d[1]] = d[2]
  end
  return P(g)
end

local syntax = P{ "Pattern",
  Pattern = Sp * V"Exp" * (-any + Cmt(Cp(), patt_error)),
  Exp = Sp * (V"Grammar" + V"Alternative"),
  Alternative = Cf(V"Seq" * ("/" * Sp * V"Seq")^0, add),
  Seq = Cf(Cc(P(true)) * V"Prefix"^0, mul),
  Prefix = "&" * Sp * V"Prefix" / function(p) return #p end
    + "!" * Sp * V"Prefix" / function(p) return -p end
    + V"Suffix",
  Suffix = Cf(V"Primary" * Sp * (Cg(V"Op") * Sp)^0, suffix),
  Op = C(S"+*?")
    + C"^" * C(S"+-"^-1) * C(R"09"^1)
    + C"->" * Sp * (str + num)
    + "->" * Sp * "{}" * Cc"->{}"
    + C"->" * Sp * Carg(1) * name / function(tag, defs, id) return tag, getdef(defs, id) end
    + C"=>" * Sp * Carg(1) * name / function(tag, defs, id) return tag, getdef(defs, id) end
    + C"~>" * Sp * Carg(1) * name / function(tag, defs, id) return tag, getdef(defs, id) end,
  Primary = "(" * V"Exp" * ")"
    + str / P
    + class
    + defined
    + "{:" * (name * ":" + Cc(nil)) * V"Exp" * ":}" / function(n, p) return Cg(p, n) end
    + "=" * name / function(n) return Cmt(Cb(n), equalcap) end
    + P"{}" / function() return Cp() end
    + "{~" * V"Exp" * "~}" / Cs
    + "{|" * V"Exp" * "|}" / Ct
    + "{" * V"Exp" * "}" / C
    + P"." * Cc(any)
    + name * Sp * -arrow / V
    + "<" * name * ">" / V,
  Grammar = Ct((V"Definition")^1) / grammar,
  Definition = name * Sp * "<-" * V"Exp" / function(n, p) return { n, p } end,
}

local re = {}

local mem = setmetatable({}, { __mode = "v" })
local fmem = setmetatable({}, { __mode = "v" })
local gmem = setmetatable({}, { __mode = "v" })

local function compile(p, defs)
  if lpeg.type(p) == "pattern" then return p end
  if type(p) ~= "string" then error("bad argument #1 to 'compile' (string expected)", 2) end
  local cp = syntax:match(p, 1, defs)
  if not cp then error("incorrect pattern", 3) end
  return cp
end

local function cached(p)
  local cp = mem[p]
  if not cp then
    cp = compile(p)
    mem[p] = cp
  end
  return cp
end

function re.compile(p, defs) return compile(p, defs) end

function re.match(s, p, i)
  return cached(p):match(s, i or 1)
end

function re.find(s, p, i)
  local f = fmem[p]
  if not f then
    f = P{ Cp() * (cached(p) / 0) * Cp() + 1 * V(1) }
    fmem[p] = f
  end
  local b, e = f:match(s, i or 1)
  if b == nil then return nil end
  return b, e - 1
end

function re.gsub(s, p, rep)
  local g = gmem[p]
  if not g then g = {} gmem[p] = g end
  local cp = g[rep]
  if not cp then
    cp = Cs((cached(p) / rep + 1)^0)
    g[rep] = cp
  end
  return cp:match(s)
end

re.updatelocale = updatelocale

return re
