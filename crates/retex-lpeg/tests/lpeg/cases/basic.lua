-- Basic constructions, operators and lpeg.match.
local P, R, S, V, B = lpeg.P, lpeg.R, lpeg.S, lpeg.V, lpeg.B
local C, Cp = lpeg.C, lpeg.Cp
local m = lpeg.match

-- Library contents.
T("version", function() return lpeg.version() end)
T("version type", function() return type(lpeg.version) end)
T("utfR", function() return lpeg.utfR end)
T("keys", function()
  local k = {} for n in pairs(lpeg) do k[#k + 1] = n end table.sort(k) return table.concat(k, " ")
end)
T("loaded", function() return package.loaded.lpeg == lpeg end)
T("type pattern", function() return lpeg.type(P"a"), lpeg.type("a"), lpeg.type(1), lpeg.type({}), lpeg.type(nil) end)
T("type none", function() return lpeg.type() end)
T("type locale", function() return lpeg.type(lpeg.locale().alpha) end)
T("userdata", function() return type(P(1)) end)
T("tostring", function() return (tostring(P(1)):match("^lpeg%-pattern: ")) ~= nil end)
T("index match", function() return P(1).match == lpeg.match, P(1).P == lpeg.P end)
T("index missing", function() return P(1).nothing end)
T("method match", function() return P"ab":match("abc") end)
T("eq", function() return P(1) == P(1) end)
T("P same", function() local p = P"a" return P(p) == p end)

-- Strings.
T("str", function() return m(P"abc", "abcd") end)
T("str fail", function() return m(P"abc", "abd") end)
T("str empty", function() return m(P"", "abc"), m(P"", "") end)
T("str long", function() return m(P(string.rep("ab", 100)), string.rep("ab", 101)) end)
T("str nul", function() return m(P"a\0b", "a\0b"), m(P"a\0b", "a\0c") end)
T("str highbytes", function() return m(P"\200\255", "\200\255x") end)
T("str short subject", function() return m(P"abc", "ab") end)
T("str number", function() return m(P"12", "123"), m(P("1"), "1") end)

-- Numbers.
T("num 0", function() return m(P(0), ""), m(P(0), "x") end)
T("num 1", function() return m(P(1), ""), m(P(1), "x"), m(P(1), "xy") end)
T("num 3", function() return m(P(3), "ab"), m(P(3), "abc"), m(P(3), "abcd") end)
T("num neg", function() return m(P(-1), ""), m(P(-1), "a"), m(P(-2), "a"), m(P(-2), "ab") end)
T("num neg3", function() return m(P(-3), "ab"), m(P(-3), "abc") end)
T("num float", function() return m(P(2.0), "abc"), m(P(1.5), "abc") end)
T("num 2^32+1", function() return m(P(2^32 + 1), "abc") end)
T("num 2^40", function() return m(P(2^40), "abc") end)
T("num big", function() return m(P(1000), string.rep("x", 999)), m(P(1000), string.rep("x", 1000)) end)
T("num int 3", function() return m(P(math.tointeger(3)), "abcd") end)

-- Booleans.
T("bool", function() return m(P(true), "a"), m(P(false), "a"), m(P(true), ""), m(P(false), "") end)

-- Functions as patterns.
T("P function", function() return m(P(function(s, i) return i + 1 end), "ab") end)
T("P function args", function() return m(P(function(s, i, ...) return true, s, i, select("#", ...) end), "ab") end)
T("P function fail", function() return m(P(function() return false end), "ab") end)

-- Sets and ranges.
T("R", function() return m(R"az", "q"), m(R"az", "Q"), m(R"az", "") end)
T("R multi", function() return m(R("az", "AZ", "09"), "Q"), m(R("az", "AZ", "09"), "5"), m(R("az", "AZ", "09"), "-") end)
T("R empty", function() return m(R(), "a"), m(R(), "") end)
T("R reversed", function() return m(R"za", "q"), m(R"za", "a") end)
T("R single", function() return m(R"aa", "a"), m(R"aa", "b") end)
T("R full", function() return m(R"\0\255", "\0"), m(R"\0\255", "\255") end)
T("R number", function() return m(R(12), "1"), m(R(12), "3") end)
T("S", function() return m(S"+-*/", "*"), m(S"+-*/", "x") end)
T("S empty", function() return m(S"", "a"), m(S"", "") end)
T("S nul", function() return m(S"a\0", "\0"), m(S"a\0", "b") end)
T("S number", function() return m(S(123), "2"), m(S(123), "4") end)
T("S single", function() return m(S"a", "a"), m(S"a", "b") end)
T("set union", function() local p = R"az" + R"AZ" return m(p, "a"), m(p, "Z"), m(p, "1") end)
T("set diff", function() local p = R"az" - S"aeiou" return m(p, "b"), m(p, "e") end)
T("set complement", function() local p = 1 - S"abc" return m(p, "a"), m(p, "d"), m(p, "") end)
T("set any diff", function() return m(P(1) - P(1), "a") end)
T("set char union", function() return m(P"a" + "b" + "c", "c"), m(P"a" + "b" + "c", "d") end)

-- Sequence.
T("seq", function() return m(P"a" * "b" * "c", "abcd"), m(P"a" * "b" * "c", "abd") end)
T("seq num", function() return m(P"a" * 2, "abcd"), m(1 * P"a", "xa") end)
T("seq true", function() return m(P"a" * true, "a"), m(true * P"a", "a") end)
T("seq false", function() return m(P"a" * false, "a"), m(false * P"a", "a") end)
T("seq empty subject", function() return m(P"" * "" * "", "") end)
T("seq long chain left", function()
  local p = P"a" for i = 1, 5000 do p = p * "b" end
  return m(p, "a" .. string.rep("b", 5000)), m(p, "a" .. string.rep("b", 4999))
end)
T("seq long chain right", function()
  local p = P"a" for i = 1, 5000 do p = "b" * p end
  return m(p, string.rep("b", 5000) .. "a")
end)

-- Ordered choice.
T("choice", function() local p = P"ab" + "a" return m(p, "ab"), m(p, "ac"), m(p, "b") end)
T("choice order", function() local p = P"a" + "ab" return m(p, "ab") end)
T("choice no backtrack", function() return m((P"a" + "ab") * "c", "abc") end)
T("choice backtrack", function() return m((P"ab" * "x" + "a") * "b", "abc") end)
T("choice false", function() return m(P(false) + "a", "a"), m(P"a" + false, "a") end)
T("choice true", function() return m(P(true) + "a", "a"), m(P"x" + true, "a") end)
T("choice many", function()
  local p = P(false) for i = 1, 200 do p = p + P("k" .. i) end
  return m(p, "k150"), m(p, "k1"), m(p, "k201")
end)
T("choice long chain", function()
  local p = P"a" for i = 1, 3000 do p = p + P("x" .. i) end
  return m(p, "x2999"), m(p, "y")
end)
T("choice nested", function() local p = (P"a" + "b") + (P"c" + "d") return m(p, "c"), m(p, "e") end)
T("choice nullable first", function() local p = P"a"^-1 + "b" return m(p, "b"), m(p, "a") end)

-- Difference and predicates.
T("diff", function() local p = P(1) - "a" return m(p, "a"), m(p, "b"), m(p, "") end)
T("diff str", function() local p = P"ab" - "abc" return m(p, "abc"), m(p, "abd") end)
T("unm", function() return m(-P"a", "a"), m(-P"a", "b"), m(-P"a", "") end)
T("unm end", function() return m(-P(1), ""), m(-P(1), "a") end)
T("unm unm", function() return m(-(-P"a"), "a"), m(-(-P"a"), "b") end)
T("len", function() return m(#P"a", "a"), m(#P"a", "b"), m(#P"ab" * "a", "ab") end)
T("len len", function() return m(#(#P"a"), "a") end)
T("and not consume", function() return m(#P"abc" * C(P(1)^0), "abcdef") end)
T("diff not consume", function() return m(-P"x" * C(P(1)^0), "abc") end)

-- Repetitions.
T("rep 0", function() return m(P"a"^0, "aaab"), m(P"a"^0, "b"), m(P"a"^0, "") end)
T("rep 1", function() return m(P"a"^1, "aaab"), m(P"a"^1, "b") end)
T("rep 3", function() return m(P"a"^3, "aab"), m(P"a"^3, "aaa"), m(P"a"^3, "aaaaa") end)
T("rep -1", function() return m(P"a"^-1, "aaab"), m(P"a"^-1, "b") end)
T("rep -3", function() return m(P"a"^-3, "aaaaa"), m(P"a"^-3, "aa"), m(P"a"^-3, "") end)
T("rep -0", function() return m(P"a"^-0, "aaa") end)
T("rep str", function() return m(P"ab"^2, "ababab"), m(P"ab"^2, "abac") end)
T("rep possessive", function() return m(P"a"^0 * "a", "aaa") end)
T("rep set", function() return m(R"09"^1, "12345x"), m(S"ab"^0, "abbaabc") end)
T("rep any", function() return m(P(1)^0, "hello"), m(P(2)^0, "hello") end)
T("rep seq", function() return m((P"a" * "b")^1, "ababac") end)
T("rep choice", function() return m((P"a" + "b")^0, "abbaxa") end)
T("rep nested", function() return m((P"a"^1 * "b")^0, "aabababx") end)
T("rep backtrack in body", function() return m((P"ab" + "a")^0, "abaab") end)
T("rep after fail", function() return m((P"ab" * "c")^0, "abcabd") end)
T("rep huge", function() return m(P"a"^0, string.rep("a", 100000)) end)
T("rep pow float", function() return m(P"a"^2.0, "aa") end)
T("rep pow string", function() return m(P"a"^"2", "aa") end)
T("rep max big", function() return m(P"a"^-300, string.rep("a", 500)) end)
T("rep max seq", function() return m((P"a" * "b")^-2, "ababab"), m((P"a" * "b")^-2, "abac") end)
T("rep min big", function() return m(P"a"^50, string.rep("a", 49)), m(P"a"^50, string.rep("a", 60)) end)
T("rep not", function() return m((1 - P"x")^0, "abcxdef") end)
T("rep and", function() return m((#P"a" * 1)^0, "aab") end)

-- Look-behind.
T("B", function() return m(P"a" * B"a", "a"), m(B"a", "a"), m(P"b" * B"a", "b") end)
T("B multi", function() return m(P"ab" * B"ab", "ab"), m(P"ab" * B"xb", "ab"), m(P"a" * B"ab", "ab") end)
T("B choice", function() return m(P"ab" * B(P"b" + "c"), "ab") end)
T("B set", function() return m(P(1) * B(R"az"), "q"), m(P(1) * B(R"az"), "Q") end)
T("B init", function() return m(B"a", "ab", 2), m(B"a", "ab", 1) end)
T("B not", function() return m(P"ab" * B(-P"x"), "ab") end)
T("B and", function() return m(P"ab" * B(#P"b"), "ab") end)
T("B true false", function() return m(B(true), ""), m(B(false), ""), m(B(0), "") end)
T("B nested", function() return m(P"ab" * B(P"b" * B"a"), "ab"), m(P"ab" * B(B"a" * P"b"), "ab") end)
T("B num", function() return m(P"abc" * B(2), "abc"), m(P"a" * B(2), "abc") end)
T("B 255", function() return m(P(string.rep("x", 300)) * B(P(255)), string.rep("x", 300)) end)
T("B grammar", function() return m(P"ab" * B(P{ "a" * V(2), P"b" }), "ab") end)
T("B consumes nothing", function() return m(P"ab" * B"b" * C(P(1)), "abc") end)
T("B start of subject", function() return m(-B(1) * "a", "a"), m(P"x" * -B(1), "x") end)
T("B negated", function() return m(P"a" * -B"b", "a"), m(P"b" * -B"b", "b") end)

-- match: init and subjects.
T("init pos", function() return m(P"b", "abc", 2), m(Cp(), "abc", 3) end)
T("init 0", function() return m(Cp(), "abc", 0), m(P"a", "abc", 0) end)
T("init -1", function() return m(Cp(), "abc", -1), m(C(1), "abc", -1) end)
T("init -3", function() return m(Cp(), "abc", -3), m(Cp(), "abc", -4), m(Cp(), "abc", -100) end)
T("init big", function() return m(Cp(), "abc", 4), m(Cp(), "abc", 5), m(Cp(), "abc", 100) end)
T("init extremes", function() return m(Cp(), "abc", math.maxinteger), m(Cp(), "abc", math.mininteger) end)
T("init empty", function() return m(Cp(), "", 0), m(Cp(), "", 1), m(Cp(), "", 2), m(Cp(), "", -1) end)
T("init nil", function() return m(P(1), "ab", nil) end)
T("init float", function() return m(Cp(), "abc", 2.0) end)
T("init string", function() return m(Cp(), "abc", "2") end)
T("subject number", function() return m(P"12", 123), m(C(P(1)^0), 1.5) end)
T("subject float", function() return m(C(P(1)^0), 2^53) end)
T("pattern string", function() return m("ab", "abc"), m("x", "abc") end)
T("pattern number", function() return m(2, "abc"), m(-1, "") end)
T("pattern bool", function() return m(true, "abc"), m(false, "abc") end)
T("pattern table", function() return m({ P"a" * lpeg.V(1) + "b" }, "aab") end)
T("pattern function", function() return m(function(s, i) return i end, "abc") end)
T("anchored", function() return m(P"b", "ab") end)
T("end position", function() return m(P"abc", "abc") end)

-- Locale.
local function members(p)
  local t = {}
  for i = 0, 255 do if m(p, string.char(i)) then t[#t + 1] = i end end
  return table.concat(t, ",")
end
T("locale fields", function()
  local k = {} for n in pairs(lpeg.locale()) do k[#k + 1] = n end table.sort(k) return table.concat(k, " ")
end)
for _, cls in ipairs { "alnum", "alpha", "cntrl", "digit", "graph", "lower", "print", "punct", "space", "upper", "xdigit" } do
  T("locale " .. cls, function() return members(lpeg.locale()[cls]) end)
end
T("locale table", function() local t = { x = 1 } local r = lpeg.locale(t) return r == t, t.x, lpeg.type(t.alpha) end)
T("locale nil", function() return type(lpeg.locale(nil)) end)
T("locale lpeg", function()
  lpeg.locale(lpeg)
  local r = m(lpeg.alpha^1, "abc1")
  for k in pairs(lpeg.locale()) do lpeg[k] = nil end
  return r
end)
