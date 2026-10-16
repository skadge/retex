-- Lua side of retex's LPeg: the public functions are thin wrappers around
-- the Rust functions, so that errors are raised as Lua errors (strings
-- with the caller's position, or the original error value).
--
-- Arguments: the table of Rust functions and the error sentinel.
-- Returns: the lpeg table, the metamethods and a type-name helper.
local raw, ERR = ...
local error, rawget, type, ipairs = error, rawget, type, ipairs
local getmt = (debug and debug.getmetatable) or getmetatable

local function chk(...)
  if ... == ERR then
    local _, v, level = ...
    error(v, level)
  end
  return ...
end

local lpeg = {}
local names = {
  "B", "C", "Carg", "Cb", "Cc", "Cf", "Cg", "Cmt", "Cp", "Cs", "Ct",
  "P", "R", "S", "V", "locale", "match", "pcode", "ptree",
  "setmaxstack", "type", "version",
}
for _, name in ipairs(names) do
  local f = raw[name]
  lpeg[name] = function(...) return chk(f(...)) end
end

local mt = {}
for _, op in ipairs { "__add", "__sub", "__mul", "__div", "__pow", "__unm", "__len" } do
  local f = raw[op]
  mt[op] = function(...) return chk(f(...)) end
end

-- The type name luaL_typeerror reports: __name of the metatable, if any.
local function typename(v)
  local m = getmt(v)
  if type(m) == "table" then
    local n = rawget(m, "__name")
    if type(n) == "string" then return n end
  end
  return type(v)
end

return lpeg, mt, typename
