-- Realistic uses of LPeg, and randomly generated patterns.
local P, R, S, V, B = lpeg.P, lpeg.R, lpeg.S, lpeg.V, lpeg.B
local C, Carg, Cb, Cc, Cf, Cg, Cmt, Cp, Cs, Ct =
  lpeg.C, lpeg.Carg, lpeg.Cb, lpeg.Cc, lpeg.Cf, lpeg.Cg, lpeg.Cmt, lpeg.Cp, lpeg.Cs, lpeg.Ct
local m = lpeg.match

-- Typical library idioms.
local utf8char = R"\0\127" + R"\194\223" * R"\128\191" + R"\224\239" * R"\128\191" * R"\128\191"
  + R"\240\244" * R"\128\191" * R"\128\191" * R"\128\191"
T("utf8 chars", function() return m(Ct(C(utf8char)^0), "aé€𝄞z") end)
T("utf8 count", function() return m(Cf(Cc(0) * (utf8char * Cc(1))^0, function(a, b) return a + b end), "aé€𝄞z") end)
T("utf8 invalid", function() return m(C(utf8char^0), "ab\255cd") end)
T("expl3 date", function()
  local pattern = Cs(16 * (Cg(S"+-" * "0000" * Cc"Z") + 3 * Cc"'" * 2 * Cc"'" + Cc"Z") * -1)
  return m(pattern, "D:20250101120000+0000"), m(pattern, "D:20250101120000+0130"), m(pattern, "D:20250101120000")
end)
T("strip", function()
  local space = S" \t\n\r"
  local nospace = 1 - space
  local stripper = space^0 * C((space^0 * nospace^1)^0)
  return m(stripper, "  hello  world \n"), m(stripper, ""), m(stripper, "   ")
end)
T("split at", function()
  local function splitat(sep)
    sep = P(sep)
    local other = C((1 - sep)^0)
    return Ct(other * (sep * other)^0)
  end
  return m(splitat(","), "a,b,,c"), m(splitat(", "), "x, y, z"), m(splitat(P","), "")
end)
T("split lines", function()
  local nl = P"\r\n" + S"\r\n"
  local line = C((1 - nl)^0)
  return m(Ct(line * (nl * line)^0), "one\r\ntwo\nthree\rfour")
end)
T("key value", function()
  local sp = S" \t"^0
  local key = C(R("az", "AZ", "__")^1)
  local value = '{' * C((1 - P"}")^0) * '}' + C((1 - S",}")^0 / function(s) return (s:gsub("%s+$", "")) end)
  local pair = sp * Cg(key * sp * "=" * sp * value) * sp
  local list = Cf(Ct("") * (pair * ("," * pair)^0)^-1, rawset)
  return m(list, "a = 1, b={x, y}, c = hello world ")
end)
T("csv", function()
  local field = '"' * Cs(((P(1) - '"') + P'""' / '"')^0) * '"' + C((1 - S',\n"')^0)
  local record = Ct(field * (',' * field)^0) * (P"\n" + -1)
  return m(record, 'a,"b,c","d""e",,f\n')
end)
T("replacer", function()
  local map = { ["&"] = "&amp;", ["<"] = "&lt;", [">"] = "&gt;" }
  local p = Cs((S"&<>" / map + 1)^0)
  return m(p, "a < b && c > d")
end)
T("replacer longest", function()
  local p = Cs(((P"abc" + P"ab" + P"a") / { a = "1", ab = "2", abc = "3" } + 1)^0)
  return m(p, "abcabaxab")
end)
T("number parser", function()
  local digits = R"09"^1
  local number = C(S"+-"^-1 * (digits * ("." * digits^-1)^-1 + "." * digits) * (S"eE" * S"+-"^-1 * digits)^-1) / tonumber
  return m(Ct((number * S" ,"^0)^0), "1 -2.5 +.5 3e2,1.5E-3")
end)
T("dimensions", function()
  local unit = C(P"pt" + "bp" + "cm" + "mm" + "in" + "em" + "ex" + "sp")
  local num = C(P"-"^-1 * R"09"^0 * ("." * R"09"^1)^-1) / tonumber
  local dim = Ct(Cg(num, "value") * S" "^0 * Cg(unit, "unit"))
  return m(Ct(dim * (P"," * S" "^0 * dim)^0), "10pt, -2.5cm, .5em")
end)
T("tex control sequences", function()
  local letter = R("az", "AZ")
  local cs = P"\\" * C(letter^1 + 1)
  local other = (1 - P"\\")^1
  return m(Ct((cs + other)^0), "\\foo bar\\\\ \\x{y}")
end)
T("balanced braces", function()
  local group = P{ "{" * ((1 - S"{}") + V(1))^0 * "}" }
  local arg = C(group) / function(s) return s:sub(2, -2) end
  return m(Ct((arg + 1)^0), "\\cmd{a{b}c}{d}x{}")
end)
T("find all positions", function()
  local function findall(p) return Ct((Cp() * P(p) + 1)^0) end
  return m(findall("ab"), "abcabdab")
end)
T("gsub count", function()
  local n = 0
  local p = Cs((P"x" / function() n = n + 1 return "y" end + 1)^0)
  local r = m(p, "axbxcx")
  return r, n
end)
T("lua long string", function()
  local equals = P"="^0
  local open = "[" * Cg(equals, "init") * "[" * P"\n"^-1
  local close = "]" * C(equals) * "]"
  local closeeq = Cmt(close * Cb"init", function(s, i, a, b) return a == b end)
  local str = open * C((P(1) - closeeq)^0) * close / 1
  return m(str, "[==[\nhello]]world]=]x]==]"), m(str, "[[ab]]")
end)
T("lua comment strip", function()
  local comment = P"--" * (1 - P"\n")^0
  local str = P'"' * (P"\\" * 1 + (1 - S'"\\'))^0 * '"'
  return m(Cs(((comment / "") + str + 1)^0), 'local x = "--no" -- yes\nprint(x) --z')
end)
T("indentation", function()
  local p = Ct((Cg(C(P" "^0) / string.len * C((1 - P"\n")^0) * P"\n"^-1) - -1)^0)
  return m(p, "a\n  b\n    c\nd")
end)
T("tokenizer", function()
  local ws = S" \t\n"^0
  local id = C(R("az", "AZ", "__") * R("az", "AZ", "09", "__")^0) / function(s) return "id:" .. s end
  local num = C(R"09"^1) / function(s) return "num:" .. s end
  local op = C(S"+-*/=(){};,") / function(s) return "op:" .. s end
  local str = '"' * C((1 - P'"')^0) * '"' / function(s) return "str:" .. s end
  return m(Ct((ws * (id + num + op + str))^0 * ws * -1), 'x = foo(1, "a b") + 42;')
end)
T("path split", function()
  local sep = S"/\\"
  local part = C((1 - sep)^1)
  return m(Ct(sep^-1 * part * (sep^1 * part)^0 * sep^0), "/usr//share\\texmf/")
end)
T("suffix", function()
  local p = (1 - (P"." * (1 - S"./")^1 * -1))^0 * "." * C((1 - S"./")^1) * -1
  return m(p, "file.tar.gz"), m(p, "noext"), m(p, "dir.d/file")
end)
T("hex decode", function()
  local hex = R("09", "af", "AF")
  local byte = C(hex * hex) / function(h) return string.char(tonumber(h, 16)) end
  return m(Cs(byte^0), "48656c6c6f")
end)
T("escape lua pattern", function()
  return m(Cs((S"^$()%.[]*+-?" / "%%%0" + 1)^0), "a.b*c(d)%")
end)
T("roman numerals", function()
  local function v(s, n) return P(s) * Cc(n) end
  local digit = v("M", 1000) + v("CM", 900) + v("D", 500) + v("CD", 400) + v("C", 100)
    + v("XC", 90) + v("L", 50) + v("XL", 40) + v("X", 10) + v("IX", 9) + v("V", 5) + v("IV", 4) + v("I", 1)
  local roman = Cf(Cc(0) * digit^1, function(a, b) return a + b end) * -1
  return m(roman, "MCMXCIV"), m(roman, "XLII"), m(roman, "ABC")
end)
T("calculator", function()
  local sp = S" "^0
  local num = C(R"09"^1) / tonumber * sp
  local function binop(a, op, b)
    if op == "+" then return a + b elseif op == "-" then return a - b
    elseif op == "*" then return a * b else return a // b end
  end
  local G = P{ "exp",
    exp = Cf(V"term" * Cg(C(S"+-") * sp * V"term")^0, binop),
    term = Cf(V"fac" * Cg(C(S"*/") * sp * V"fac")^0, binop),
    fac = num + "(" * sp * V"exp" * ")" * sp,
  }
  return m(sp * G * -1, " 2 * (3 + 4) - 10 / 3 ")
end)
T("xml-ish", function()
  local name = C(R("az", "AZ")^1)
  local attr = Cg(name * '="' * C((1 - P'"')^0) * '"')
  local G = P{ "elem",
    elem = Ct(Cg(Cc"elem", "kind") * "<" * Cg(name, "tag") * Cg(Cf(Ct("") * (" " * attr)^0, rawset), "attrs") * ">"
      * (V"elem" + C((1 - P"<")^1))^0 * "</" * Cmt(C(R("az", "AZ")^1) * Cb"tag", function(s, i, a, b) return a == b end) * ">"),
  }
  return m(G, '<a x="1" y="2">text<b>inner</b>tail</a>')
end)
T("many matches", function()
  local p = C(R"az"^1)
  local total = 0
  for i = 1, 2000 do
    local w = m(p, "word" .. (i % 7) .. "x")
    total = total + #w
  end
  return total
end)
T("Carg replacement", function()
  local p = Cs((P"$" * C(R"az"^1) * Carg(1) / function(k, t) return t[k] end + 1)^0)
  return m(p, "hello $name, $x!", 1, { name = "world", x = "!" })
end)
T("table capture rows", function()
  local cell = C((1 - S"|\n")^0)
  local row = Ct(cell * ("|" * cell)^0)
  return m(Ct(row * ("\n" * row)^0), "a|b\nc|d|e")
end)
T("anywhere search", function()
  local function anywhere(p) return (1 - P(p))^0 * Cp() * P(p) * Cp() end
  return m(anywhere("needle"), "haystack with needle inside")
end)
T("word boundaries", function()
  local alpha = R("az", "AZ")
  local function atword(p) return P{ (P(p) * -alpha) + alpha^0 * (1 - alpha)^1 * V(1) } end
  return m(atword("the") * Cp(), "other then the end"), m(atword("the"), "other")
end)

-- Randomly generated patterns: a fixed-seed generator, so texlua and
-- retex build the same patterns.
local seed = 20251016
local function rnd(n)
  seed = (seed * 1103515245 + 12345) % 2147483648
  return (seed >> 8) % n + 1
end
local alphabet = { "a", "b", "c", "ab", "ba", "abc", "" }
local function str(v) if type(v) == "table" then return "T" .. #v end return tostring(v) end
local function upper(...) local t = { ... } for i = 1, #t do t[i] = str(t[i]):upper() end return table.unpack(t) end
local function join(...) local t = { ... } for i = 1, #t do t[i] = str(t[i]) end return "<" .. table.concat(t, ",") .. ">" end

local gen
local function leaf()
  local k = rnd(8)
  if k == 1 then return P(alphabet[rnd(#alphabet)])
  elseif k == 2 then return S"ab"
  elseif k == 3 then return R"bc"
  elseif k == 4 then return P(rnd(3) - 1)
  elseif k == 5 then return P(-rnd(2))
  elseif k == 6 then return P"a"
  elseif k == 7 then return P(true)
  else return P"c" end
end
gen = function(d)
  if d <= 0 then return leaf() end
  local k = rnd(30)
  if k <= 4 then return gen(d - 1) * gen(d - 1)
  elseif k <= 7 then return gen(d - 1) + gen(d - 1)
  elseif k == 8 then return gen(d - 1) - gen(d - 1)
  elseif k == 9 then return -gen(d - 1)
  elseif k == 10 then return #gen(d - 1)
  elseif k == 11 then return gen(d - 1)^(rnd(3) - 1)
  elseif k == 12 then return gen(d - 1)^-(rnd(3))
  elseif k == 13 then return C(gen(d - 1))
  elseif k == 14 then return Ct(gen(d - 1))
  elseif k == 15 then return Cs(gen(d - 1))
  elseif k == 16 then return Cg(gen(d - 1), "k")
  elseif k == 17 then return Cg(gen(d - 1))
  elseif k == 18 then return gen(d - 1) * Cb"k"
  elseif k == 19 then return Cp()
  elseif k == 20 then return Cc(rnd(9))
  elseif k == 21 then return gen(d - 1) / "[%0%1]"
  elseif k == 22 then return gen(d - 1) / (rnd(3) - 1)
  elseif k == 23 then return gen(d - 1) / { a = "A", b = "B", ab = "AB", [""] = "E" }
  elseif k == 24 then return gen(d - 1) / upper
  elseif k == 25 then return Cf(gen(d - 1), join)
  elseif k == 26 then return Cmt(gen(d - 1), function(s, i, ...) return (#s + i) % 3 ~= 0 and i end)
  elseif k == 27 then local b = B(gen(d - 1)) return b
  elseif k == 28 then
    return P{ "s", s = gen(d - 1) * V"t" + gen(d - 1), t = gen(d - 1) }
  elseif k == 29 then return C(gen(d - 1)) * Carg(1)
  else return leaf() end
end
local subjects = { "", "a", "b", "ab", "ba", "abc", "aab", "abab", "cab", "bbbc", "abcabc", "aaaaab" }
for i = 1, 400 do
  T("fuzz " .. i, function()
    local ok, p = pcall(gen, 1 + rnd(4))
    if not ok then return "build", p end
    local out = {}
    for j, s in ipairs(subjects) do
      out[j] = ser({ pcall(m, p, s, 1 + (j % 3), "arg") })
    end
    return table.concat(out, ";")
  end)
end

-- Deeper random patterns, matched against longer subjects.
seed = 7
local long_subjects = { "abcabcabc", "aaaabbbbcccc", "cabbage", "", "abababababab", "ccccccccccc" }
for i = 1, 600 do
  T("deep fuzz " .. i, function()
    local ok, p = pcall(gen, 3 + rnd(4))
    if not ok then return "build", p end
    local out = {}
    for j, s in ipairs(long_subjects) do
      out[j] = ser({ pcall(m, p, s, j % 4, "x") })
    end
    return table.concat(out, ";")
  end)
end
