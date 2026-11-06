-- Captures.
local P, R, S, V = lpeg.P, lpeg.R, lpeg.S, lpeg.V
local C, Carg, Cb, Cc, Cf, Cg, Cmt, Cp, Cs, Ct =
  lpeg.C, lpeg.Carg, lpeg.Cb, lpeg.Cc, lpeg.Cf, lpeg.Cg, lpeg.Cmt, lpeg.Cp, lpeg.Cs, lpeg.Ct
local m = lpeg.match
local function cat(...) return table.concat({ ... }, "+") end
local function count(...) return select("#", ...), ... end

-- Simple captures.
T("C", function() return m(C"abc", "abcd") end)
T("C empty", function() return m(C"", "abc"), m(C(P"a"^0), "bc") end)
T("C nested", function() return m(C(C"a" * C"b"), "ab") end)
T("C deep nested", function() return m(C(C(C(C"a"))), "a") end)
T("C seq", function() return m(C"a" * C"b" * C"c", "abc") end)
T("C fail", function() return m(C"a" * "x", "ab") end)
T("C rep", function() return m(C"a"^0, "aaab") end)
T("C rep opt", function() return m(C"a"^-1, "b"), m(C(P"a"^-1), "b") end)
T("C choice", function() return m(C"x" + C"a", "a") end)
T("C backtrack drops", function() return m(C"a" * "x" + C"ab", "ab") end)
T("C in pred", function() return m(#C"a" * C(1), "a") end)
T("C in not", function() return m(-C"b" * C(1), "a") end)
T("C in diff", function() return m(C(1) - C"b", "a") end)
T("C many", function() return select("#", m(C(1)^0, string.rep("x", 10000))) end)
T("C many values", function() return select("#", m(C(1)^0, string.rep("x", 300000))) end)
T("C long match", function() return #m(C(P(1)^0), string.rep("x", 100000)) end)
T("C init", function() return m(C(P(1)^0), "hello", 3) end)
T("C nul", function() return m(C(P(1)^0), "a\0b") end)
T("C after Cp", function() return m(Cp() * C"ab" * Cp(), "ab") end)
T("C large count", function() return select("#", m(C(1)^0, string.rep("x", 999)) ) end)

-- Position captures.
T("Cp", function() return m(Cp(), "abc"), m(P"ab" * Cp(), "abc") end)
T("Cp init", function() return m(Cp(), "abc", 2) end)
T("Cp several", function() return m(Cp() * 1 * Cp() * 1 * Cp(), "ab") end)
T("Cp rep", function() return m((1 * Cp())^0, "abc") end)

-- Constant captures.
T("Cc", function() return m(Cc(1, "x", true), "") end)
T("Cc none", function() return m(Cc(), "abc") end)
T("Cc nil", function() return count(m(Cc(nil), "")) end)
T("Cc nils", function() return count(m(Cc(nil, nil), "")) end)
T("Cc table", function() local t = {} return m(Cc(t), "") == t end)
T("Cc many", function()
  local t = {} for i = 1, 300 do t[i] = i end
  return select("#", m(Cc(table.unpack(t)), ""))
end)
T("Cc seq", function() return m(Cc(1) * "a" * Cc(2), "a") end)
T("Cc empty then value", function() return m(Cc() * Cc(5), "") end)

-- Argument captures.
T("Carg", function() return m(Carg(1) * Carg(2), "a", 1, "x", "y") end)
T("Carg nil", function() return count(m(Carg(1), "a", 1, nil)) end)
T("Carg absent", function() return m(Carg(2), "a", 1, "x") end)
T("Carg none", function() return m(Carg(1), "a") end)
T("Carg string idx", function() return m(Carg("1"), "", 1, "q") end)
T("Carg table", function() local t = {} return m(Carg(1), "", 1, t) == t end)
T("Carg 3", function() return m(Carg(3), "a", nil, 1, 2, 3) end)
T("Carg in fail", function() return m(Carg(5) * "x" + "a", "a", 1) end)

-- Group captures.
T("Cg anon", function() return m(Cg(C"a" * C"b"), "ab") end)
T("Cg anon nocap", function() return m(Cg(P"ab"), "ab") end)
T("Cg anon empty", function() return m(Cg(Cc()), "ab") end)
T("Cg named", function() return m(Cg(C"a", "k"), "ab") end)
T("Cg named seq", function() return m(Cg(C"a", "k") * C"b", "ab") end)
T("Cg nil key", function() return m(Cg(C"a", nil), "a") end)
T("Cg false key", function() return m(Ct(Cg(Cc(1), false)), "") end)
T("Cg num key", function() return m(Ct(Cg(Cc(5), 1) * Cc(9)), "") end)
T("Cg num key2", function() return m(Ct(Cc(9) * Cg(Cc(5), 1)), "") end)
T("Cg nested anon", function() return m(Cg(Cg(C"a") * C"b"), "ab") end)
T("Cg anon of named", function() return m(Cg(Cg(C"a", "k")), "ab") end)

-- Back captures.
T("Cb", function() return m(Cg(C"a", "k") * Cb"k", "ab") end)
T("Cb twice", function() return m(Cg(C"a", "k") * Cb"k" * Cb"k", "ab") end)
T("Cb multi", function() return m(Cg(C"a" * C"b", "k") * Cb"k", "ab") end)
T("Cb nocap", function() return m(Cg(P"ab", "k") * Cb"k", "ab") end)
T("Cb missing", function() return m(Cb"x", "a") end)
T("Cb missing table", function() return m(Cb({}), "a") end)
T("Cb missing bool", function() return m(Cb(true), "a") end)
T("Cb missing num", function() return m(Cb(1.5), "a"), m(Cb(7), "a") end)
T("Cb latest", function() return m(Cg(Cc(1), "k") * Cg(Cc(2), "k") * Cb"k", "") end)
T("Cb outer", function() return m(Cg(Cc(1), "k") * Cg(Cg(Cc(2), "k") * Cb"k"), "") end)
T("Cb not in complete", function() return m(Cg(Cc(1), "k") * Cg(Cg(Cc(2), "k")) * Cb"k", "") end)
T("Cb not in table", function() return m(Cg(Cc(1), "k") * Ct(Cg(Cc(2), "k")) * Cb"k", "") end)
T("Cb not in C", function() return m(Cg(Cc(1), "k") * C(Cg(Cc(2), "k")) * Cb"k", "") end)
T("Cb group in group", function() return m(Cg(Cg(Cc(2), "k") * Cc(3), "k") * Cb"k", "") end)
T("Cb self", function() return m(Cg(Cb"k", "k"), "") end)
T("Cb inside own group", function() return m(Cg(Cc(1), "k") * Cg(Cb"k" * Cc(2), "k") * Cb"k", "") end)
T("Cb inside own group only", function() return m(Ct(Cg(C"a" * Cb"k", "k")), "ab") end)
T("Cb num key", function() return m(Cg(Cc(1), 1) * Cb(1.0), "") end)
T("Cb table key", function() local k = {} return m(Cg(Cc(1), k) * Cb(k), "") end)
T("Cb after backtrack", function() return m((Cg(Cc"x", "k") * "z" + P(true)) * Cb"k", "a") end)
T("Cb backtrack keeps old", function() return m(Cg(Cc"old", "k") * (Cg(Cc"new", "k") * "z" + P(true)) * Cb"k", "a") end)
T("Cb in rep", function() return m(Cg(C(1), "k") * (Cb"k" * 1)^0, "abc") end)
T("Cb reevaluates", function()
  local n = 0
  local p = Cg(P"a" / function() n = n + 1 return n end, "k") * Cb"k" * Cb"k"
  local a, b = m(p, "ab")
  return a, b, n
end)
T("Cb in Ct", function() return m(Ct(Cg(Cc(5, 6), "k") * Cb"k"), "") end)
T("Cb of empty group", function() return m(Cg(Cc(), "k") * Cb"k", "xy") end)
T("Cb nested ref", function() return m(Cg(Cc(1), "a") * Cg(Cb"a" * Cc(2), "b") * Cb"b", "") end)
T("Cb from Cmt", function() return m(Cg(Cc"x", "k") * Cmt(Cb"k", function(s, i, v) return i, v end), "ab") end)
T("Cb long lists", function()
  local p = Cg(C(1), "k") * (C(1) * Cb"k")^0
  return select("#", m(p, string.rep("x", 500)))
end)

-- Table captures.
T("Ct", function() return m(Ct(C"a" * C"b"), "ab") end)
T("Ct empty", function() return m(Ct(P"ab"), "ab"), m(Ct(""), "") end)
T("Ct nil values", function() return m(Ct(Cc(nil, 1, nil)), "") end)
T("Ct nil len", function() local t = m(Ct(Cc(nil, 1, nil)), "") return t[2] end)
T("Ct named", function() return m(Ct(Cg(C"a", "x") * C"b"), "ab") end)
T("Ct named multi", function() return m(Ct(Cg(Cc(5, 6), "k") * Cg(Cc(7), "k")), "") end)
T("Ct named empty", function() return m(Ct(Cg(Cc(), "k") * Cc(1)), "") end)
T("Ct named nil", function() return m(Ct(Cg(Cc(nil), "k")), "") end)
T("Ct named nocap", function() return m(Ct(Cg(P"ab", "k")), "ab") end)
T("Ct C", function() return m(Ct(C(C"a" * C"b")), "ab") end)
T("Ct nested", function() return m(Ct(Ct(C"a") * C"b"), "ab") end)
T("Ct groups", function() return m(Ct(Cg(C"a" * C"b") * Cg(C"c" * C"d", "k")), "abcd") end)
T("Ct rep", function() return m(Ct(C(1)^0), "abc") end)
T("Ct split", function()
  local sep = P","
  local elem = C((1 - sep)^0)
  return m(Ct(elem * (sep * elem)^0), "a,b,,c")
end)
T("Ct big", function() return #m(Ct(C(1)^0), string.rep("y", 20000)) end)
T("Ct numeric group key", function() return m(Ct(C"a" * Cg(C"b", 1)), "ab") end)
T("Ct function values", function() return m(Ct((C(1) / string.upper)^0), "abc") end)
T("Ct cmt values", function() return m(Ct(Cmt(C(1), function(s, i, c) return i, c, c end)), "a") end)

-- Substitution captures.
T("Cs", function() return m(Cs((P"a" / "A" + 1)^0), "banana") end)
T("Cs nocap", function() return m(Cs(P"ab"), "abc") end)
T("Cs empty", function() return m(Cs(P""), "ab") end)
T("Cs number", function() return m(Cs(P"a" / function() return 1.5 end), "a"), m(Cs(P"a" / function() return 7 end), "a") end)
T("Cs float int", function() return m(Cs(P"a" / function() return 2^53 end), "a") end)
T("Cs bignum", function() return m(Cs(P"a" / function() return 1e100 end), "a") end)
T("Cs table value", function() return m(Cs(P"a" / { a = {} }), "a") end)
T("Cs bool value", function() return m(Cs(P"a" / { a = true }), "a") end)
T("Cs nested", function() return m(Cs(C(P"a" / "X") * P"b"), "ab") end)
T("Cs multi", function() return m(Cs(Cc(1, 2) * P"a"), "ab") end)
T("Cs Cp", function() return m(Cs(P"a" * Cp() * P"b"), "ab") end)
T("Cs func none", function() return m(Cs(P"a" / function() end), "ab") end)
T("Cs named", function() return m(Cs(Cg(P"a" / "X", "k") * P"b" / "Y"), "ab") end)
T("Cs named only", function() return m(Cs(Cg(P"a" / "X", "k") * P"b"), "ab") end)
T("Cs cmt", function() return m(Cs(Cmt(P"a", function(s, i) return i, "Z" end) * "b"), "ab") end)
T("Cs cmt novalue", function() return m(Cs(Cmt(P"a", function(s, i) return i end) * "b"), "ab") end)
T("Cs Cs", function() return m(Cs(Cs(P"a" / "1") * P"b" / "2"), "ab") end)
T("Cs inner Cs", function() return m(Cs(Cs(P"a" / "1" * P"b") * P"c"), "abc") end)
T("Cs table capture", function() return m(Cs(Ct(P"a")), "ab") end)
T("Cs gsub", function()
  local function gsub(s, patt, repl) return m(Cs(((P(patt) / repl) + 1)^0), s) end
  return gsub("hello world", "o", "0"), gsub("abc", "", "-"), gsub("aaa", "a", { a = "b" })
end)
T("Cs grow", function() return #m(Cs((P"a" / "aaaa" + 1)^0), string.rep("a", 1000)) end)
T("Cs Cc inside", function() return m(Cs(P"x" * Cc"!" * P"y"), "xy") end)
T("Cs Carg", function() return m(Cs((P"$" * Carg(1) + 1)^0), "a$b$", 1, "Q") end)
T("Cs rep captures", function() return m(Cs((C(1) / "<%1>")^0), "abc") end)

-- String captures.
T("str cap", function() return m(C"a" * C"b" / "%2%1", "ab") end)
T("str cap %0", function() return m(P"ab" / "[%0]", "abc") end)
T("str cap n", function() return m((C"a" * Cc(1, 2) * C"b") / "[%0|%1|%2|%3]", "ab") end)
T("str cap bad idx", function() return m((C"a" * Cc(1, 2) * C"b") / "[%4]", "ab") end)
T("str cap nocap", function() return m(P"ab" / "[%0|%1]", "ab") end)
T("str cap group", function() return m((Cg(C"a" * C"b") * Cc"z") / "[%1|%2]", "ab") end)
T("str cap named", function() return m((Cg(C"a", "k") * Cc"z") / "[%1|%2]", "ab") end)
T("str cap empty Cc", function() return m((Cc() * Cc"z") / "[%1|%2]", "ab") end)
T("str cap pos", function() return m((Cp() * Cc"z") / "[%1|%2]", "ab") end)
T("str cap bool", function() return m(Cc(true) / "[%1]", "ab") end)
T("str cap table", function() return m(Cc({}) / "%1", "a") end)
T("str cap float", function() return m(Cc(12.5) / "x%1y", "a") end)
T("str cap escape", function() return m(C"a" / "%%%x%%", "a") end)
T("str cap trailing %", function() return m(C"a" / "a%", "a") end)
T("str cap literal", function() return m(P"a" / "lit", "a") end)
T("str cap nested C", function() return m((C(C"a") * C"b") / "%1-%2-%3", "ab") end)
T("str cap nested C2", function() return m((C(C"a") * C"b") / "%2", "ab") end)
T("str cap many", function()
  return m((C"a" * C"b" * C"c" * C"d" * C"e" * C"f" * C"g" * C"h" * C"i" * C"j") / "%9%10", "abcdefghij")
end)
T("str cap Cg multi", function() return m((Cg(Cc(1, 2)) * C"b") / "%1 %2", "b") end)
T("str cap Cg empty", function() return m((Cg(P"a") * C"b") / "%1 %2", "ab") end)
T("str cap func", function() return m(((P"a" / function() return "F", "G" end) * C"b") / "%1 %2", "ab") end)
T("str cap func none", function() return m(((P"a" / function() end) * C"b") / "%1 %2", "ab") end)
T("str cap table cap", function() return m(Ct(C"a") / "%1", "a") end)
T("str cap Cs", function() return m(Cs(P"a" / "b") / "<%1>", "a") end)
T("str cap deep", function() return m(C(C(C"a" * C"b") * C"c") / "%1|%2|%3|%4|%5", "abc") end)
T("str cap after 9", function()
  local p = C"a" * C"b" * C"c" * C"d" * C"e" * C"f" * C"g" * C"h" * C"i" * C"j" * C"k"
  return m(p / "%9", "abcdefghijk")
end)
T("str cap in C", function() return m(C(C"a" / "%1%1"), "a") end)
T("str cap empty fmt", function() return m(C"a" / "", "a") end)
T("str cap rep", function() return m((C(1) / "%1%1")^0, "abc") end)
T("str cap Cmt", function() return m(Cmt(C"a", function(s, i, c) return i, c .. "!" end) / "%1", "a") end)
T("str cap Cmt pos", function() return m(Cmt(P"a", function(s, i) return i end) * C"b" / "%1", "ab") end)

-- Numbered captures.
T("num cap", function() return m((C"a" * C"b") / 2, "ab"), m((C"a" * C"b") / 1, "ab") end)
T("num cap 0", function() return m((C"a" * C"b") / 0, "ab") end)
T("num cap 0 calls", function()
  local n = 0
  local r = m(P"a" / function() n = n + 1 end / 0, "a")
  return r, n
end)
T("num cap nocap", function() return m(P"ab" / 1, "ab") end)
T("num cap nocap 2", function() return m(P"ab" / 2, "ab") end)
T("num cap too big", function() return m(C"a" / 2, "a") end)
T("num cap named", function() return m((Cg(C"a", "k") * C"b") / 1, "ab") end)
T("num cap named only", function() return m(Cg(C"a", "k") / 1, "ab") end)
T("num cap multi", function() return m((Cc(1, 2, 3) * C"b") / 3, "b") end)
T("num cap float", function() return m(C"a" / 1.0, "a"), m(C"a" / 1.5, "a") end)
T("num cap nested", function() return m(C(C"a" * C"b") / 3, "ab") end)

-- Query captures.
T("query", function() return m(C"a" / { a = 1 }, "a"), m(C"b" / { a = 1 }, "b") end)
T("query nokey", function() return m(P"ab" / { ab = 5 }, "ab") end)
T("query first", function() return m((C"a" * C"b") / { a = 7, b = 8 }, "ab") end)
T("query meta", function() return m(P"ab" / setmetatable({}, { __index = function(_, k) return k .. "!" end }), "ab") end)
T("query named", function() return m(Cg(C"a", "k") / { a = 1 }, "a") end)
T("query false", function() return count(m(C"a" / { a = false }, "a")) end)
T("query number key", function() return m(Cc(2) / { "x", "y" }, "") end)
T("query nil key", function() return m(Cc(nil) / { [1] = 1 }, "") end)
T("query in seq", function() return m(C"a" / { a = "A" } * C"b", "ab") end)

-- Function captures.
T("func", function() return m(C"a" / string.upper, "a") end)
T("func nocap", function() return m(P"ab" / count, "ab") end)
T("func named", function() return m(Cg(C"a", "k") / count, "ab") end)
T("func empty", function() return m(Cc() / count, "ab") end)
T("func noret", function() return m(P"a" / function() end, "ab") end)
T("func nils", function() return count(m(P"a" / function() return nil, nil end, "ab")) end)
T("func multi ret", function() return m(C"a" / function(x) return x, x, x end, "a") end)
T("func args", function() return m((C"a" * Cc(1) * Cp()) / count, "a") end)
T("func error", function() return m(P"a" / function() error("boom") end, "a") end)
T("func error table", function()
  local e = { "obj" }
  local ok, err = pcall(m, P"a" / function() error(e) end, "a")
  return ok, err == e
end)
T("func error level0", function() return m(P"a" / function() error("plain", 0) end, "a") end)
T("func not called on fail", function()
  local n = 0
  local r = m(P"a" / function() n = n + 1 end * "x", "ab")
  return r, n
end)
T("func once per match", function()
  local n = 0
  local r = m((P"a" / function() n = n + 1 end)^0, "aaa")
  return r, n
end)
T("func nested order", function()
  local log = {}
  local function f(tag) return function(...) log[#log + 1] = tag return ... end end
  m((C"a" / f"inner") / f"outer" * (C"b" / f"second"), "ab")
  return table.concat(log, ",")
end)
T("func receives match", function() return m(P"abc" / function(s) return #s end, "abcd") end)
T("func nested values", function() return m((C"a" * (C"b" / string.upper)) / cat, "ab") end)

-- Fold captures.
T("fold", function() return m(Cf(Cc(1, 2) * Cc(3, 4) * Cc(5), cat), "") end)
T("fold sum", function()
  local num = R"09"^1 / tonumber
  return m(Cf(num * ("," * num)^0, function(a, b) return a + b end), "10,20,30")
end)
T("fold novalue", function() return m(Cf(P"a", print), "a") end)
T("fold empty", function() return m(Cf(Cc(), print), "a") end)
T("fold empty2", function() return m(Cf(Cc(1) * Cc(), cat), "") end)
T("fold ret none", function() return count(m(Cf(Cc(1) * Cc(2), function() end), "")) end)
T("fold ret many", function() return m(Cf(Cc(1) * Cc(2), function(a, b) return a + b, 9 end), "") end)
T("fold named", function() return m(Cf(Cc(1) * Cg(Cc(2), "k"), cat), "") end)
T("fold named first", function() return m(Cf(Cg(Cc(1), "k") * Cc(2), cat), "") end)
T("fold nested", function() return m(Cf(Cc(1) * C(Cc(2)), cat), "") end)
T("fold table", function()
  local pair = Cg(C(R"az"^1) * "=" * C(R"az"^1)) * P","^-1
  return m(Cf(Ct("") * pair^0, rawset), "a=b,c=d")
end)
T("fold group values", function() return m(Cf(Cc(0) * Cg(Cc(1, 2)) * Cg(Cc(3, 4)), cat), "") end)
T("fold position", function() return m(Cf(Cp() * Cp(), cat), "") end)
T("fold single", function() return m(Cf(Cc"only", cat), "") end)
T("fold error", function() return m(Cf(Cc(1) * Cc(2), function() error("ferr") end), "") end)

-- Match-time captures.
T("Cmt pos", function() return m(Cmt(P"a", function(s, i) return i end), "ab") end)
T("Cmt true", function() return m(Cmt(P"a", function() return true end), "ab") end)
T("Cmt false", function() return m(Cmt(P"a", function() return false end), "ab") end)
T("Cmt nil", function() return m(Cmt(P"a", function() return nil end), "ab") end)
T("Cmt none", function() return m(Cmt(P"a", function() end), "ab") end)
T("Cmt advance", function() return m(Cmt(P"a", function(s, i) return #s + 1 end), "abc") end)
T("Cmt too far", function() return m(Cmt(P"a", function(s, i) return 10 end), "abc") end)
T("Cmt backwards", function() return m(Cmt(P"ab", function(s, i) return 1 end), "abc") end)
T("Cmt zero", function() return m(Cmt(P"a", function() return 0 end), "ab") end)
T("Cmt string", function() return m(Cmt(P"ab", function() return "x" end), "abc") end)
T("Cmt numeric string", function() return m(Cmt(P"ab", function() return "3" end), "abc") end)
T("Cmt table", function() return m(Cmt(P"ab", function() return {} end), "abc") end)
T("Cmt float", function() return m(Cmt(P"ab", function() return 3.0 end), "abc") end)
T("Cmt float frac", function() return m(Cmt(P"ab", function() return 3.5 end), "abc") end)
T("Cmt values", function() return m(Cmt(C"a" * C"b", function(s, i, ...) return i, ... end), "abc") end)
T("Cmt extra values", function() return m(Cmt(P"a", function(s, i) return i, 1, nil, 3 end), "a") end)
T("Cmt args", function() return m(Cmt(P"ab", function(s, i, ...) return true, s, i, select("#", ...), ... end), "abc") end)
T("Cmt args named", function() return m(Cmt(Cg(C"a", "k"), function(s, i, ...) return true, select("#", ...), ... end), "abc") end)
T("Cmt args empty cc", function() return m(Cmt(Cc(), function(s, i, ...) return true, select("#", ...), ... end), "abc") end)
T("Cmt args cc nil", function() return m(Cmt(Cc(nil), function(s, i, ...) return true, select("#", ...) end), "abc") end)
T("Cmt init", function() return m(Cmt(P"b", function(s, i) return true, i end), "abc", 2) end)
T("Cmt nested", function()
  return m(Cmt(C"a" * Cmt(C"b", function(s, i, c) return i, c:upper() end), function(s, i, ...) return i, ... end), "ab")
end)
T("Cmt called once", function()
  local n = 0
  local p = Cmt(P"a", function(s, i) n = n + 1 return i end) * "x" + "ab"
  return m(p, "ab"), n
end)
T("Cmt in pred", function()
  local n = 0
  local r = m(#Cmt(P"a", function(s, i) n = n + 1 return i end) * 1, "a")
  return r, n
end)
T("Cmt in not", function()
  local n = 0
  local r = m(-Cmt(P"a", function(s, i) n = n + 1 return false end) * 1, "a")
  return r, n
end)
T("Cmt in loop", function()
  local n = 0
  local r = m((Cmt(1, function(s, i) n = n + 1 return i end))^0, "abcd")
  return r, n
end)
T("Cmt loop values", function() return m(Ct((Cmt(C(1), function(s, i, c) return i, c .. c end))^0), "abc") end)
T("Cmt backtrack values", function()
  local p = Cmt(C(1), function(s, i, c) return i, c end) * "x" + C(2)
  return m(p, "ab")
end)
T("Cmt error", function() return m(Cmt(P"ab", function() error("boom") end), "abc") end)
T("Cmt error table", function()
  local e = {}
  local ok, err = pcall(m, Cmt(P"a", function() error(e) end), "a")
  return ok, err == e
end)
T("Cmt sees evaluated", function()
  return m(Cmt(Ct(C(1)^0), function(s, i, t) return i, #t end), "abc")
end)
T("Cmt string compare", function()
  local eq = P"=" ^ 0
  local open = "[" * Cg(eq, "init") * "[" * P"\n"^-1
  local close = "]" * C(eq) * "]"
  local closeeq = Cmt(close * Cb"init", function(s, i, a, b) return a == b end)
  local str = open * C((P(1) - closeeq)^0) * close / 1
  return m(str, "[==[a]]b]=]c]==]rest")
end)
T("Cmt Carg", function() return m(Cmt(Carg(1), function(s, i, a) return i, a * 2 end), "", 1, 21) end)
T("Cmt deep", function()
  local p = P"x"
  for i = 1, 50 do p = Cmt(p, function(s, i) return i end) end
  return m(p, "x")
end)
T("Cmt many", function()
  local n = 0
  local p = (Cmt(P(1), function(s, i) n = n + 1 return i, i end))^0
  local r = select("#", m(p, string.rep("a", 2000)))
  return r, n
end)
T("Cmt dyn backtrack", function()
  local p = (Cmt(P(1), function(s, i) return i, i end) * "!" + P(1))^0
  return m(Ct(p), "a!bc!d")
end)

-- Interactions.
T("caps after fail branch", function() return m((C"a" * "x" + C"a" * "y") * C(1), "ayz") end)
T("caps in loop backtrack", function() return m((C"a" * "b")^0 * C(1), "ababac") end)
T("caps and pred", function() return m(#(C"a" * C"b") * C(2), "ab") end)
T("caps empty values", function() return m(Cc() * P"a", "a") end)
T("named in seq", function() return m(Cg(C"a", "k") * Cg(C"b", "j"), "ab") end)
T("only named groups", function() return m(Cg(Cc(1), "x") * Cg(Cc(2), "y"), "ab") end)

-- lpeg.B and the captures of a grammar: only the rules the initial rule
-- reaches count (found by fuzzing against texlua).
T("B grammar unused capture", function() return lpeg.match(lpeg.B(P{"a"; a = P"x"; b = P(1) / 3}) * 1, "xy", 2) end)
T("B grammar unused capture not", function() return lpeg.match(lpeg.B(-P{"a"; a = P"x"; b = P(1) / 3}), "") end)
T("B grammar used capture", function() local p = lpeg.B(P{"a"; a = V"b"; b = P(1) / 3}) return p end)

-- A not-predicate tests the first character first: a match-time capture
-- in a pattern that cannot match there is not called (found by fuzzing).
T("not skips Cmt", function() local r = m(-(P"a" - #Cmt(S"x", function(s, i) return i - 1 end)), "x") return r end)
T("not runs Cmt", function() local r = m(-C(#Cmt(S"x", function(s, i) return i - 1 end)), "x") return r end)

-- p^n builds its sequence without simplifying it: P(false)^1 has no
-- fixed length for lpeg.B (found by fuzzing).
T("B of false^1", function() local r = m(lpeg.B(P(false)^1), "ayx") return r end)
T("B of false^0", function() local r = m(lpeg.B(P(false)^0), "ayx") return r end)

-- A predicate holding a match-time capture that may run without consuming
-- input does not test the first character: the capture runs (found by
-- fuzzing).
T("not runs empty Cmt", function() local r = m(-(-Cmt(true, function(s, i) error("called") end) * "a"), "z") return r end)
T("and runs empty Cmt", function() local r = m((#Cmt(true, function(s, i) error("called") end) * "a") + 1, "z") return r end)
T("not runs Cb in Cmt", function() local r = m(-(-Cmt(Cb"v", function(s, i) return i end) * "a"), "z") return r end)
T("not skips consuming Cmt", function() local r = m(-(-Cmt(S"x", function(s, i) error("called") end) * "a"), "x") return r end)
T("choice runs empty Cmt at end", function() local r = m(Cmt(P(0), function(s, i) return i + 1 end) * 1 + "a", "ab", 100) return r end)
T("grammar runs empty Cmt at end", function() local r = m(P{"a"; a = Cmt(P(0), function(s, i) return i + 1 end) * 1 + "a"}, "ab", 100) return r end)
T("rep tests first", function() local r = m((P"\0" - Cmt("a", function(s, i) error("called") end))^0, "a") return r end)
T("repmax tests first", function() local r = m((P"\0" - Cmt("a", function(s, i) error("called") end))^-3, "a") return r end)
T("rep1 runs body once", function() local r = m((P"\0" - Cmt("a", function(s, i) error("called") end))^1, "a") return r end)
T("and intersects follow", function() local r = m(-(#Cmt(S"x", function(s, i) error("called") end) * "a"), "x") return r end)
T("and at end of not", function() local r = m(-((#lpeg.locale().space^1 - Cmt(P(2), function(s, i) error("called") end)) / "x"), "c ") return r end)
T("too many results", function() local r = select("#", m(C(1)^0, string.rep("x", 1200000))) return r end)
T("many results in a table", function() local r = #m(Ct(C(1)^0), string.rep("x", 1200000)) return r end)
