-- Grammars, grammar errors and the backtrack stack.
local P, R, S, V = lpeg.P, lpeg.R, lpeg.S, lpeg.V
local C, Cb, Cc, Cg, Cmt, Cp, Cs, Ct = lpeg.C, lpeg.Cb, lpeg.Cc, lpeg.Cg, lpeg.Cmt, lpeg.Cp, lpeg.Cs, lpeg.Ct
local m = lpeg.match

-- Basic grammars.
T("equalcount", function()
  local g = P{ "S",
    S = "a" * V"B" + "b" * V"A" + "",
    A = "a" * V"S" + "b" * V"A" * V"A",
    B = "b" * V"S" + "a" * V"B" * V"B",
  } * -1
  return m(g, "aabb"), m(g, "abab"), m(g, "aab"), m(g, "")
end)
T("balanced", function()
  local b = P{ "(" * ((1 - S"()") + V(1))^0 * ")" }
  return m(b, "(a(b)c)d"), m(b, "(a(b c)"), m(b, "()")
end)
T("anywhere", function()
  local function anywhere(p) return P{ Cp() * p * Cp() + 1 * V(1) } end
  return m(anywhere("world"), "hello world!")
end)
T("numeric rules", function() return m(P{ V(2), V(3), P"x" }, "x") end)
T("initial by name", function() return m(P{ "b", a = P"a", b = P"b" * V"a" }, "ba") end)
T("initial pattern at 1", function() return m(P{ P"a" * V"x", x = P"b" }, "ab") end)
T("rule key float", function() return m(P{ 2.0, [2] = P"z" }, "z") end)
T("rule key table", function() local k = {} return m(P{ V(k), [k] = P"t" }, "t") end)
T("rule key bool", function() return m(P{ V(true), [true] = P"t" }, "t") end)
T("nested grammar", function()
  local inner = P{ "x", x = P"a" * V"y", y = P"b" }
  return m(P{ "s", s = inner * V"t", t = P"c" }, "abc")
end)
T("nested grammar same names", function()
  local inner = P{ "s", s = P"i" }
  return m(P{ "s", s = inner * "o" }, "io")
end)
T("grammar reuse", function()
  local g = P{ "s", s = P"a" * V"s" + "" }
  return m(g * g, "aaa"), m(g * "b" * g, "aaba")
end)
T("grammar in loop", function() local g = P{ "s", s = P"ab" } return m(g^1, "ababx") end)
T("grammar recursion depth", function()
  local g = P{ "s", s = "(" * V"s" * ")" + "" }
  return m(g, string.rep("(", 150) .. string.rep(")", 150))
end)
T("grammar tail recursion", function()
  local g = P{ "s", s = "a" * V"s" + "b" }
  return m(g, string.rep("a", 50000) .. "b")
end)
T("grammar captures", function()
  local g = P{ "list", list = Ct((V"item" * ","^-1)^0), item = C(R"az"^1) + V"sub", sub = "(" * V"list" * ")" }
  return m(g, "a,(b,c),d")
end)
T("grammar Cb across rules", function()
  local g = P{ "s", s = Cg(C(1), "k") * V"t", t = Cb"k" * 1 }
  return m(g, "ab")
end)
T("grammar arith", function()
  local Space = S" \n\t"^0
  local Number = C(P"-"^-1 * R"09"^1) * Space
  local TermOp = C(S"+-") * Space
  local FactorOp = C(S"*/") * Space
  local Open, Close = "(" * Space, ")" * Space
  local function eval(x)
    if type(x) == "string" then return tonumber(x) end
    local op1 = eval(x[1])
    for i = 2, #x, 2 do
      local op, op2 = x[i], eval(x[i + 1])
      if op == "+" then op1 = op1 + op2 elseif op == "-" then op1 = op1 - op2
      elseif op == "*" then op1 = op1 * op2 elseif op == "/" then op1 = op1 / op2 end
    end
    return op1
  end
  local G = P{ "Exp",
    Exp = Ct(V"Term" * (TermOp * V"Term")^0),
    Term = Ct(V"Factor" * (FactorOp * V"Factor")^0),
    Factor = Number + Open * V"Exp" * Close,
  }
  G = Space * G * -1
  return eval(m(G, "3 + 5*9 / (1+1) - 12"))
end)
T("grammar fold eval", function()
  local Space = S" "^0
  local Number = C(R"09"^1) / tonumber * Space
  local function ev(a, op, b)
    if op == "+" then return a + b elseif op == "-" then return a - b elseif op == "*" then return a * b else return a / b end
  end
  local G = P{ "Exp",
    Exp = lpeg.Cf(V"Term" * Cg(C(S"+-") * Space * V"Term")^0, ev),
    Term = lpeg.Cf(V"Factor" * Cg(C(S"*/") * Space * V"Factor")^0, ev),
    Factor = Number + "(" * Space * V"Exp" * ")" * Space,
  }
  return m(G, "2 * (3 + 4) - 5")
end)

-- Grammar construction errors.
T("no initial", function() return P{} end)
T("no initial named", function() return P{ "a" } end)
T("no initial bool key", function() return P{ [true] = V"x" } end)
T("initial not pattern", function() return P{ 1 } end)
T("initial str value", function() return P{ "S", S = "a" } end)
T("initial num value", function() return P{ "S", S = 1 } end)
T("initial table value", function() return P{ "S", S = {} } end)
T("initial func value", function() return P{ "S", S = function() end } end)
T("initial table key", function() local k = {} return P{ k, [k] = V"x" } end)
T("rule not pattern", function() return P{ "S", S = V"T", T = true } end)
T("rule key 1 string", function() return P{ [1] = "x", x = "y", [2] = "z" } end)
T("rule num key not pattern", function() return P{ [1] = 2, [2] = "z" } end)
T("undefined", function() return P{ "A", A = V"B" } end)
T("undefined float", function() return P{ 2.5, [2.5] = V"x" } end)
T("undefined bool", function() return P{ V(true) } end)
T("undefined table", function() return P{ V({}) } end)
T("undefined big", function() return P{ V(2^63) } end)
T("undefined negzero", function() return P{ V(-0.0) } end)
T("undefined none", function() return P{ V() } end)
T("undefined in unused", function() return P{ "C", A = V"Z", C = P"c" } end)
T("left recursive", function() return P{ "A", A = V"A" * "a" } end)
T("left recursive mutual", function() return P{ "A", A = V"B" * "a", B = P"x"^-1 * V"A" } end)
T("left recursive initial", function() return P{ "B", A = V"B" * "a", B = V"A" } end)
T("left recursive numeric", function() return P{ V(1) * "a" } end)
T("left recursive unused", function() return P{ "C", A = V"A" * "a", C = P"c" } end)
T("left recursive choice", function() return P{ "A", A = P"x" + V"A" } end)
T("left recursive pred", function() return P{ "A", A = #V"A" * "x" } end)
T("left recursive not", function() return P{ "A", A = -V"A" * "x" } end)
T("left recursive rep", function() return P{ "A", A = P"x" * (V"A")^-1 + V"A"^-1 * "y" } end)
T("left recursive capture", function() return P{ "A", A = C(V"A") * "x" } end)
T("left recursive cmt", function() return P{ "A", A = Cmt(V"A", function() return true end) * "x" } end)
T("left recursive after nullable", function() return P{ "A", A = P"x"^0 * V"A" } end)
T("left recursive after true", function() return P{ "A", A = P(true) * V"A" } end)
T("left recursive after false", function() return P{ "A", A = P(false) * V"A" } end)
T("left recursive after B", function() return P{ "A", A = lpeg.B"x" * V"A" } end)
T("left recursive after Cp", function() return P{ "A", A = Cp() * V"A" } end)
T("not left recursive", function() return m(P{ "A", A = "x" * V"A" + "y" }, "xxy") end)
T("left recursive B", function() return lpeg.B(P{ V(1) }) end)
T("empty loop", function() return P{ "S", S = V"A"^0, A = P"" } end)
T("empty loop nullable rule", function() return P{ "S", S = V"A"^1, A = P"a"^0 } end)
T("empty loop unused", function() return P{ "C", A = V"C"^0, C = P"" } end)
T("empty loop nonnull", function() return m(P{ "C", A = V"C"^0, C = P"c" }, "ccc") end)
T("empty loop nested rule", function() return P{ "S", S = P"x" * V"A", A = (V"B")^0, B = P(true) } end)
T("empty loop rep max", function() return m(P{ "S", S = V"A"^-2 * "x", A = P"" }, "x") end)
T("too many rules", function()
  local t = { "r1" } for i = 1, 1001 do t["r" .. i] = P"a" end
  local r = P(t)
  return r
end)
T("max rules", function()
  local t = { "r1" } for i = 1, 1000 do t["r" .. i] = P"a" end return m(P(t), "a")
end)
T("rule outside grammar", function() return m(V"a", "x") end)
T("rule outside num", function() return m(V(12), "x") end)
T("rule outside bool", function() return m(V(false), "x") end)
T("rule outside nested", function() return m(P"a" * (P"b" + V"c"), "ab") end)
T("V in pattern then grammar", function()
  local x = V"A" * "b"
  return m(P{ "S", S = x, A = P"a" }, "ab")
end)
T("V none", function() return lpeg.type(V()) end)

-- Loops at construction.
T("loop empty", function() return P""^0 end)
T("loop empty 1", function() return P""^1 end)
T("loop nested", function() return (P"a"^0)^1 end)
T("loop pred", function() return (#P"a")^0 end)
T("loop not", function() return (-P"a")^0 end)
T("loop cmt", function() return (Cmt(P"", function() return true end))^0 end)
T("loop func", function() return (P(function() return true end))^0 end)
T("loop B", function() return (lpeg.B"a")^0 end)
T("loop true", function() return P(true)^0 end)
T("loop false", function() return m(P(false)^0, "a") end)
T("loop Cc", function() return (Cc(1))^0 end)
T("loop Cp", function() return Cp()^0 end)
T("loop choice nullable", function() return (P"a" + "")^0 end)
T("loop neg ok", function() return lpeg.type(P""^-3) end)
T("loop V outside", function() return lpeg.type(V"x"^0) end)
T("loop rep max body", function() return (P"a"^-1)^0 end)
T("loop P(-1)", function() return P(-1)^0 end)
T("loop num 0", function() return P(0)^0 end)

-- Backtrack stack.
local paren = P{ "(" * V(1) * ")" + "" }
local function pr(n) return string.rep("(", n) .. string.rep(")", n) end
T("stack 199", function() return m(paren, pr(199)) end)
T("stack 200", function() return m(paren, pr(200)) end)
T("stack x 398", function()
  local g = P{ "(" * V(1) * ")" + "x" }
  return m(g, string.rep("(", 398) .. "x" .. string.rep(")", 398))
end)
T("stack x 399", function()
  local g = P{ "(" * V(1) * ")" + "x" }
  return m(g, string.rep("(", 399) .. "x" .. string.rep(")", 399))
end)
T("stack opt 397", function() return m(P{ "(" * V(1) * ")" }^-1, pr(397)) end)
T("stack opt 398", function() return m(P{ "(" * V(1) * ")" }^-1, pr(398)) end)
T("stack two alts", function()
  local g = P{ P"(" * V(1) * ")" + P"(" * V(1) * "]" + "" }
  return m(g, pr(199)), pcall(m, g, pr(200))
end)
T("stack non tail", function()
  local g = P{ ("a" * V(1) + "b") * "c" }
  local function s(n) return string.rep("a", n) .. "b" .. string.rep("c", n + 1) end
  return m(g, s(398)), pcall(m, g, s(399))
end)
T("stack mixed", function()
  local g = P{ "a" * V(1) * "c" + "b" * V(1) + "" }
  local function s(n) return string.rep("a", n) .. string.rep("c", n) end
  return m(g, s(199)), pcall(m, g, s(200))
end)
T("stack tail call", function() return m(P{ "a" * V(1) + "b" }, string.rep("a", 100000) .. "b") end)
T("stack loop", function() return m((P"a" * P"b"^-1)^0 * -1, string.rep("a", 10000)) end)
T("stack setmax 10", function() lpeg.setmaxstack(10) return m(paren, pr(199)), pcall(m, paren, pr(200)) end)
T("stack setmax 1", function() lpeg.setmaxstack(1) return m(paren, pr(5)) end)
T("stack setmax 450", function() lpeg.setmaxstack(450) return m(paren, pr(224)), pcall(m, paren, pr(225)) end)
T("stack setmax 1000", function() lpeg.setmaxstack(1000) return m(paren, pr(499)), pcall(m, paren, pr(500)) end)
T("stack setmax big", function() lpeg.setmaxstack(100000) return m(paren, pr(20000)) end)
T("stack not nest", function()
  local p = P"a" for i = 1, 500 do p = -p end
  return m(p, "a")
end)
T("stack and nest", function()
  local p = P"a" for i = 1, 300 do p = #p end
  return m(p, "a")
end)
T("stack choice nest", function()
  local p = P"a" for i = 1, 500 do p = (p * "x" + "y") end
  return m(p, "y")
end)
T("stack rep nest", function()
  local p = P"a" for i = 1, 300 do p = (p * "x")^0 * "b" end
  return m(p, "b")
end)

-- Grammars and captures, more complex.
T("json-ish", function()
  local ws = S" \t\n"^0
  local function tok(p) return p * ws end
  local G = P{ "value",
    value = ws * (V"object" + V"array" + V"string" + V"number" + tok(C"true") + tok(C"false") + tok(C"null")),
    object = Ct(tok"{" * (V"pair" * (tok"," * V"pair")^0)^-1 * tok"}"),
    pair = Cg(V"string" * tok":" * V"value"),
    array = Ct(tok"[" * (V"value" * (tok"," * V"value")^0)^-1 * tok"]"),
    string = tok('"' * C((1 - S'"\\' + "\\" * P(1))^0) * '"'),
    number = tok(C(P"-"^-1 * R"09"^1 * ("." * R"09"^1)^-1) / tonumber),
  }
  return m(G, '{"a": [1, 2.5, "x"], "b": {"c": null}, "d": true}')
end)
T("grammar Cs", function()
  local g = P{ "s", s = Cs((V"esc" + 1)^0), esc = P"&" / "&amp;" + P"<" / "&lt;" }
  return m(g, "a<b&c")
end)
T("grammar Cmt", function()
  local g = P{ "s", s = Cmt(C(R"09"^1), function(s, i, d) return i + tonumber(d), d end) * C(1) }
  return m(g, "2abc")
end)
T("grammar back ref", function()
  local g = P{ "s", s = Cg(C(R"az"^1), "tag") * ":" * V"body", body = C((1 - P";")^0) * ";" * Cb"tag" }
  return m(g, "em:hi;")
end)
T("indented blocks", function()
  local g = P{ "block",
    block = Ct(Cg(P" "^0, "ident") * V"line" * ((Cmt(Cb"ident" * C(P" "^0), function(s, i, a, b) return a == b end) * -P" " * V"line") + #Cmt(Cb"ident" * C(P" "^1), function(s, i, a, b) return #b > #a end) * V"block")^0),
    line = C((1 - P"\n")^0) * "\n",
  }
  return m(g, "a\n  b\n  c\nd\n")
end)

-- Which patterns LPeg considers unable to fail: `p + q` drops `q` when
-- `p` cannot fail, which shows in grammar checks and in lpeg.B.
local nofail_probes = {
  { "a*", P"a"^0 }, { "a^-1", P"a"^-1 }, { "a^-3", P"a"^-3 }, { "true*a*", P(true) * P"a"^0 },
  { "a*true", P"a"^0 * P(true) }, { "a*b*", P"a"^0 * P"b"^0 }, { "a+true", P"a" + P(true) },
  { "a+b*", P"a" + P"b"^0 }, { "#true", #P(true) }, { "#a*", #(P"a"^0) }, { "-false", -P(false) },
  { "C(a*)", C(P"a"^0) }, { "Ct(a*)", Ct(P"a"^0) }, { "Cs(a*)", Cs(P"a"^0) }, { "Cg(a*)", Cg(P"a"^0) },
  { "Cg(a*,k)", Cg(P"a"^0, "k") }, { "a*/f", P"a"^0 / print }, { "a*/1", P"a"^0 / 1 },
  { "a*/s", P"a"^0 / "x" }, { "a*/t", P"a"^0 / {} }, { "Cf", lpeg.Cf(P"a"^0, print) },
  { "Cmt(true)", Cmt(P(true), print) }, { "P(func)", P(print) }, { "Cc", Cc(1) }, { "Cp", Cp() },
  { "Cb", Cb"x" }, { "Carg", lpeg.Carg(1) }, { "B(true)", lpeg.B(true) }, { "B(a)", lpeg.B"a" },
  { "P(0)", P(0) }, { "P(-1)", P(-1) }, { "grammar a*", P{ P"a"^0 } },
  { "grammar call a*", P{ V(2), P"a"^0 } }, { "false", P(false) }, { "a", P"a" }, { "true", P(true) },
  { "V outside", V"zz" + true }, { "grammar rec", P{ P"a" * V(1) + "" } }, { "-a*", -(P"a"^0) },
}
for _, probe in ipairs(nofail_probes) do
  T("nofail " .. probe[1], function() local g = P{ probe[2] + V(1) } return lpeg.type(g) end)
end
local behind_probes = {
  { "Cs(true)+abc", function() return Cs(P(true)) + P"abc" end },
  { "C(true)+abc", function() return C(P(true)) + P"abc" end },
  { "C(a)+abc", function() return C"a" + P"abc" end },
  { "abc+C(a)", function() return P"abc" + C"a" end },
  { "Cp+abc", function() return Cp() + P"abc" end },
  { "Cc+abc", function() return Cc(1) + P"abc" end },
  { "a+abc", function() return P"a" + P"abc" end },
  { "true^-2", function() return P(true)^-2 end },
  { "a^-2", function() return P"a"^-2 end },
  { "(#a)^-2", function() return (#P"a")^-2 end },
  { "C(true^-2)", function() return C(P(true)^-2) end },
  { "C(b+cc)", function() return C(P"b" + "cc") end },
  { "false^0", function() return P(false)^0 end },
  { "grammar rec", function() return P{ "a" * V(1) + "b" } end },
  { "long cap", function() return C(P(string.rep("a", 300))) end },
  { "long var", function() return P(string.rep("a", 300)) * P"a"^0 end },
  { "a+C(false)", function() return P"a" + C(P(false)) end },
  { "ab+(false*c)", function() return P"ab" + (P(false) * "c") end },
  { "ab+(c*false)", function() return P"ab" + (P"c" * P(false)) end },
  { "false*a", function() return P(false) * "a" end },
  { "a+C(c-c)", function() return P"a" + C(P"c" - P"c") end },
  { "a+C(cc-c)", function() return P"a" + C(P"cc" - P"c") end },
  { "a+C(S'')", function() return P"a" + C(lpeg.S"") end },
  { "a+C(R())", function() return P"a" + C(lpeg.R()) end },
  { "a+false*a*", function() return P"a" + P(false) * P"a"^0 end },
}
for _, probe in ipairs(behind_probes) do
  T("behind " .. probe[1], function() local b = lpeg.B(probe[2]()) return lpeg.type(b) end)
end

-- The rule named for a left-recursive cycle (found by fuzzing).
T("left recursion names", function()
  local out = {}
  for n = 1, 12 do
    local g = {"r1"}
    for k = 1, n do g["r" .. k] = V("r" .. (k % n + 1)) * "x" end
    local ok, e = pcall(P, g)
    out[#out+1] = n .. ":" .. tostring(e):match("'(.-)'")
  end
  for t = 1, 4 do
    local g = {"s1"}
    for k = 1, t do g["s" .. k] = V(k < t and ("s" .. (k + 1)) or "r1") * "x" end
    for k = 1, 3 do g["r" .. k] = V("r" .. (k % 3 + 1)) * "x" end
    local ok, e = pcall(P, g)
    out[#out+1] = "tail" .. t .. ":" .. tostring(e):match("'(.-)'")
  end
  return table.concat(out, " ")
end)

-- A call at the end of a rule is a jump: right recursion runs in
-- constant stack, also through a call at the head of a sequence (found
-- by fuzzing).
T("tail call after test", function() local r = m(P{"a"; a = 1 * V"a" + ""}, string.rep("x", 1000)) return r end)
T("tail call char", function() local r = m(P{"a"; a = "x" * V"a" + ""}, string.rep("x", 1000)) return r end)
T("tail call head rule", function() local r = m(P{"a"; a = V"b" * V"a" + ""; b = P(1)}, string.rep("x", 1000)) return r end)
T("tail call in choice", function() local r = m(P{"a"; a = P(1) * (V"a" + "")}, string.rep("x", 1000)) return r end)
T("tail call optional", function() local r = m(P{"a"; a = P(1) * V"a"^-1}, string.rep("x", 1000)) return r end)
T("tail call capture", function() local r = m(P{"a"; a = C(1) * V"a" + ""}, string.rep("x", 1000)) return r end)
T("no tail call before predicate", function() local r = m(P{"a"; a = 1 * V"a" + #P(1)}, string.rep("x", 1000)) return r end)
