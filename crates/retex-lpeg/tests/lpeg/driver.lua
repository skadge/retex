-- Differential test driver for LPeg.
--
-- Runs every case of a case file and prints one line per case: the case
-- name, a tab, and the serialized results of pcall(case). The same driver
-- runs under texlua (to record the reference) and under retex's lpeg.
--
-- Usage: texlua driver.lua CASEFILE
--    or: load(driver)(case_source, true) from an embedding.
local src, embedded = ...
local from_file = not embedded
if from_file then
  local f = assert(io.open(src or arg[1], "rb"))
  src = f:read("a")
  f:close()
end

local lpeg = lpeg or require "lpeg"
local out = {}

local function esc(s)
  return '"' .. s:gsub('[%c"\\\128-\255]', function(c)
    if c == '"' then return '\\"' elseif c == "\\" then return "\\\\" end
    return string.format("\\%03d", c:byte())
  end) .. '"'
end

local ser

local function serkey(k, seen)
  return ser(k, seen)
end

ser = function(v, seen)
  local t = type(v)
  if t == "string" then return esc(v)
  elseif t == "number" then
    if math.type(v) == "integer" then return tostring(v) end
    return "f" .. string.format("%.17g", v)
  elseif t == "table" then
    seen = seen or {}
    if seen[v] then return "<cycle>" end
    seen[v] = true
    local keys = {}
    for k in pairs(v) do keys[#keys + 1] = { serkey(k, seen), k } end
    table.sort(keys, function(a, b) return a[1] < b[1] end)
    local parts = {}
    for _, k in ipairs(keys) do parts[#parts + 1] = k[1] .. "=" .. ser(v[k[2]], seen) end
    seen[v] = nil
    return "{" .. table.concat(parts, ",") .. "}"
  elseif t == "userdata" then
    if lpeg.type(v) == "pattern" then return "<pattern>" end
    return "<userdata>"
  elseif t == "function" then return "<function>"
  else return tostring(v) end
end

-- Error positions are compared only in cases named "pos: ...", which are
-- written without tail calls: a tail call into a Lua function replaces the
-- caller's frame, so the position of an error raised by a tail-called
-- library function written in Lua differs from a C library's.
local function result(keep_pos, ok, ...)
  local n = select("#", ...) + 1
  local parts = { ser(ok) }
  for i = 2, n do
    local v = (select(i - 1, ...))
    if not ok and i == 2 and type(v) == "string" and not keep_pos then
      v = v:gsub("^cases:%d+: ", "")
    end
    parts[i] = ser(v)
  end
  return n .. ":" .. table.concat(parts, " ")
end

local names = {}
local function T(name, f)
  assert(not names[name], "duplicate case " .. name)
  names[name] = true
  out[#out + 1] = name .. "\t" .. result(name:sub(1, 4) == "pos:", pcall(f))
  lpeg.setmaxstack(400)
end

local env = setmetatable({ T = T, lpeg = lpeg, ser = ser }, { __index = _G })
local chunk = assert(load(src, "=cases", "t", env))
chunk()
local res = table.concat(out, "\n") .. "\n"
if from_file then io.write(res) end
return res
