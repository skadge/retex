-- LPeg micro-benchmarks. Runs under texlua (`texlua lpeg_bench.lua`) and
-- under retex's lpeg (`cargo run --release -p retex-lpeg --example bench`).
local P, R, S, V, C, Cs, Ct, Cc, Cg, Cf = lpeg.P, lpeg.R, lpeg.S, lpeg.V, lpeg.C, lpeg.Cs, lpeg.Ct, lpeg.Cc, lpeg.Cg, lpeg.Cf
local clock = os.clock

local function bench(name, f)
  f() -- warm-up
  local t0 = clock()
  local n = 0
  repeat
    f()
    n = n + 1
  until clock() - t0 > 0.5
  local dt = (clock() - t0) / n
  print(string.format("%-28s %10.3f ms", name, dt * 1000))
end

local words = {}
for i = 1, 20000 do words[i] = ("word" .. i % 97) end
local text = table.concat(words, " ")                 -- ~170 KB
local lines = table.concat(words, "\n")
local csv = string.rep("alpha,beta,\"gam,ma\",delta\n", 5000)

local short = P"ab"^1 * -1
bench("1e5 short matches", function()
  for i = 1, 100000 do lpeg.match(short, "ababab") end
end)

local ident = R("az", "AZ") * R("az", "AZ", "09")^0
local word_start = C(ident)
bench("1e5 captures", function()
  for i = 1, 100000 do lpeg.match(word_start, "identifier42 rest") end
end)

local sp = S" \n"
local split = Ct(C((1 - sp)^1) * (sp^1 * C((1 - sp)^1))^0)
bench("split 170KB", function() lpeg.match(split, text) end)

local gsub = Cs((P"word1" / "W" + 1)^0)
bench("Cs gsub 170KB", function() lpeg.match(gsub, text) end)

local nl = P"\n"
local count = Cf(Cc(0) * ((1 - nl)^0 * nl * Cc(1))^0, function(a, b) return a + b end)
bench("fold count lines", function() lpeg.match(count, lines) end)

local find = (1 - P"word96")^0 * lpeg.Cp()
bench("search 170KB", function() lpeg.match(find, text .. "word96") end)

local field = '"' * Cs(((P(1) - '"') + P'""' / '"')^0) * '"' + C((1 - S',\n"')^0)
local record = Ct(field * ("," * field)^0) * P"\n"
local file = Ct(record^0)
bench("csv 130KB", function() lpeg.match(file, csv) end)

local ws = S" \t\n"^0
local function tok(p) return p * ws end
local json = P{ "value",
  value = ws * (V"object" + V"array" + V"string" + V"number" + tok(P"true" * Cc(true)) + tok(P"false" * Cc(false))),
  object = Ct(tok"{" * (Cg(V"string" * tok":" * V"value") * (tok"," * Cg(V"string" * tok":" * V"value"))^0)^-1 * tok"}"),
  array = Ct(tok"[" * (V"value" * (tok"," * V"value")^0)^-1 * tok"]"),
  string = tok('"' * C((1 - S'"\\' + "\\" * P(1))^0) * '"'),
  number = tok(C(P"-"^-1 * R"09"^1 * ("." * R"09"^1)^-1) / tonumber),
}
local items = {}
for i = 1, 3000 do items[i] = '{"id": ' .. i .. ', "name": "item' .. i .. '", "tags": ["a", "b"], "ok": true}' end
local jsontext = "[" .. table.concat(items, ", ") .. "]"
bench("json 200KB", function() lpeg.match(json, jsontext) end)

local utf8char = R"\0\127" + R"\194\223" * R"\128\191" + R"\224\239" * R"\128\191" * R"\128\191"
local utfcount = Cf(Cc(0) * (utf8char * Cc(1))^0, function(a, b) return a + b end)
local utext = string.rep("aé€x", 20000)
bench("utf8 count 160KB", function() lpeg.match(utfcount, utext) end)

bench("compile patterns", function()
  for i = 1, 2000 do
    local p = (P"x" * R"az"^1 + S"+-" * C(R"09"^1)) / tostring
    lpeg.match(p, "x1")
  end
end)
