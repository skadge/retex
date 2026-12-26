-- lualibs' additions to Lua's libraries that packages call, for the
-- documents that use them without loading lualibs themselves: in
-- lualatex, luaotfload loads lualibs at the start of every run. The
-- behaviour is lualatex's as observed (crates/retex-cli/tests/otf.rs,
-- `lualibs_functions`), not lualibs' code. A name already defined (a
-- package that loaded part of lualibs itself) is left as it is.

local type, next, pairs, ipairs, tostring, tonumber = type, next, pairs, ipairs, tostring, tonumber
local concat, insert, sort, unpack = table.concat, table.insert, table.sort, table.unpack
local floor, format, byte, char = math.floor, string.format, string.byte, string.char

local function define(t, name, f)
  if t[name] == nil then t[name] = f end
end

-- Packages that find a name missing load lualibs' module for it
-- themselves (luamplib: `if not lfs.modification then
-- require"lualibs-file" end`). With these functions defined they may
-- skip the modules the others need: lualibs-lpeg's patterns, which
-- lualibs-file uses. A module of lualibs is loaded after lualibs-lpeg.
do
  local require = require
  _G.require = function(name, ...)
    if type(name) == "string" and name:find("^lualibs%-")
        and name ~= "lualibs-lpeg" and name ~= "lualibs-lua"
        and not package.loaded[name] and not package.loaded["lualibs-lpeg"] then
      require("lualibs-lpeg")
    end
    return require(name, ...)
  end
end

---------------------------------------------------------------------------
-- table

-- Keys sorted: numbers first, in order, then the others by their
-- string (lualibs' order, observed).
local function sortedkeys(t)
  local keys = {}
  for k in next, t do keys[#keys + 1] = k end
  sort(keys, function(a, b)
    local ta, tb = type(a), type(b)
    if ta == "number" and tb == "number" then return a < b end
    if ta == "number" then return true end
    if tb == "number" then return false end
    return tostring(a) < tostring(b)
  end)
  return keys
end

local function sortedhash(t)
  if not t then return function() end end
  local keys, i = sortedkeys(t), 0
  return function()
    i = i + 1
    local k = keys[i]
    if k ~= nil then return k, t[k] end
  end
end

local function fastcopy(t, metatabletoo)
  local c = {}
  for k, v in next, t do
    if type(v) == "table" then v = fastcopy(v, metatabletoo) end
    c[k] = v
  end
  if metatabletoo then
    local mt = getmetatable(t)
    if mt then setmetatable(c, mt) end
  end
  return c
end

local function merge(t, ...)
  t = t or {}
  for i = 1, select("#", ...) do
    local s = select(i, ...)
    if s then for k, v in next, s do t[k] = v end end
  end
  return t
end

local function imerge(t, ...)
  for i = 1, select("#", ...) do
    local s = select(i, ...)
    if s then for j = 1, #s do t[#t + 1] = s[j] end end
  end
  return t
end

-- table.serialize's layout (observed): arrays of plain values on one
-- line, `{ 1, "a" }`; other tables one entry a line, indented by a space
-- a level, the array part first, then the other keys in sortedkeys'
-- order as `[key]=`; floats in hexadecimal outside one-line arrays.
local function quote(s)
  return '"' .. s:gsub('[\\"\n]', { ["\\"] = "\\\\", ['"'] = '\\"', ["\n"] = "\\n" }) .. '"'
end

local function scalar(v, inline)
  local tv = type(v)
  if tv == "string" then return quote(v) end
  if tv == "number" then
    if math.type(v) == "integer" or inline then return tostring(v) end
    if v ~= v or v == math.huge or v == -math.huge then return tostring(v) end
    return format("%a", v)
  end
  if tv == "boolean" then return tostring(v) end
  return quote(tostring(v))
end

local function key(k)
  if type(k) == "string" then return "[" .. quote(k) .. "]" end
  return "[" .. scalar(k, true) .. "]"
end

-- Whether `t` is a non-empty array of plain values.
local function simple(t)
  local n = #t
  if n == 0 then return false end
  local count = 0
  for k, v in next, t do
    count = count + 1
    local tv = type(v)
    if type(k) ~= "number" or (tv ~= "string" and tv ~= "number" and tv ~= "boolean") then
      return false
    end
  end
  return count == n
end

local function inline(t)
  local o = {}
  for i = 1, #t do o[i] = scalar(t[i], true) end
  return "{ " .. concat(o, ", ") .. " }"
end

local function serialize_body(t, depth, out, seen)
  local pad = string.rep(" ", depth)
  local n = #t
  local function value(v)
    if type(v) ~= "table" then return scalar(v) end
    if seen[v] then return quote(tostring(v)) end
    if next(v) == nil then return "{}" end
    if simple(v) then return inline(v) end
    return nil
  end
  local function entry(prefix, v)
    local s = value(v)
    if s then
      out[#out + 1] = pad .. prefix .. s .. ","
    else
      seen[v] = true
      out[#out + 1] = pad .. prefix .. "{"
      serialize_body(v, depth + 1, out, seen)
      out[#out + 1] = pad .. "},"
      seen[v] = nil
    end
  end
  for i = 1, n do entry("", t[i]) end
  for _, k in ipairs(sortedkeys(t)) do
    if not (math.type(k) == "integer" and k >= 1 and k <= n) then
      entry(key(k) .. "=", t[k])
    end
  end
end

local function serialize(t, name, specification)
  local prefix
  if name == nil then
    prefix = "t="
  elseif name == true or name == "return" then
    prefix = "return "
  elseif name == false then
    prefix = ""
  elseif type(name) == "string" and name:match("^[%a_][%w_]*$") then
    prefix = name .. "="
  else
    prefix = "[" .. quote(tostring(name)) .. "]="
  end
  if type(t) ~= "table" then return prefix .. scalar(t) end
  if simple(t) and not specification then return prefix .. inline(t) end
  local out = { prefix .. "{" }
  serialize_body(t, 1, out, { [t] = true })
  out[#out + 1] = "}"
  return concat(out, "\n")
end

local function setmetatablefield(field)
  return function(t, f)
    if f == nil then t, f = {}, t end
    if field == "__index" and f == "table" then
      f = function(tt, k) local v = {} rawset(tt, k, v) return v end
    end
    local mt = getmetatable(t)
    if mt then mt[field] = f else setmetatable(t, { [field] = f }) end
    return t
  end
end

define(table, "append", function(t, list)
  local n = #t
  for i = 1, #list do t[n + i] = list[i] end
  return t
end)
define(table, "prepend", function(t, list)
  local n = #list
  for i = 1, n do insert(t, i, list[i]) end
  return t
end)
define(table, "keys", function(t)
  local keys = {}
  for k in next, t do keys[#keys + 1] = k end
  return keys
end)
define(table, "sortedkeys", sortedkeys)
define(table, "sortedhashkeys", sortedkeys)
define(table, "sortedhash", sortedhash)
define(table, "sortedpairs", sortedhash)
define(table, "tohash", function(t, value)
  local h = {}
  if value == nil then value = true end
  if t then for i = 1, #t do h[t[i]] = value end end
  return h
end)
define(table, "fromhash", function(t)
  local l = {}
  for k, v in next, t do if v then l[#l + 1] = k end end
  return l
end)
define(table, "fastcopy", fastcopy)
define(table, "merge", merge)
define(table, "merged", function(...) return merge({}, ...) end)
define(table, "imerge", imerge)
define(table, "imerged", function(...) return imerge({}, ...) end)
define(table, "mirrored", function(t)
  local m = {}
  for k, v in next, t do m[k] = v; m[v] = k end
  return m
end)
define(table, "contains", function(t, v)
  if t then for i = 1, #t do if t[i] == v then return i end end end
  return false
end)
define(table, "is_empty", function(t) return not t or next(t) == nil end)
define(table, "has_one_entry", function(t)
  if not t then return false end
  local k = next(t)
  return k ~= nil and next(t, k) == nil
end)
define(table, "unique", function(t)
  local u, seen = {}, {}
  for i = 1, #t do
    local v = t[i]
    if not seen[v] then seen[v] = true; u[#u + 1] = v end
  end
  return u
end)
define(table, "reversed", function(t)
  local r, n = {}, #t
  for i = 1, n do r[i] = t[n - i + 1] end
  return r
end)
define(table, "reverse", function(t)
  local n = #t
  for i = 1, floor(n / 2) do t[i], t[n - i + 1] = t[n - i + 1], t[i] end
  return t
end)
define(table, "count", function(t)
  local n = 0
  for _ in next, t do n = n + 1 end
  return n
end)
define(table, "sub", function(t, i, j) return { unpack(t, i, j) } end)
define(table, "flattened", function(t)
  local f = {}
  local function add(s)
    for i = 1, #s do
      if type(s[i]) == "table" then add(s[i]) else f[#f + 1] = s[i] end
    end
  end
  add(t)
  return f
end)
define(table, "sequenced", function(t, sep)
  sep = sep or " | "
  local o = {}
  if #t > 0 then
    for i = 1, #t do o[i] = tostring(t[i]) end
  else
    for _, k in ipairs(sortedkeys(t)) do o[#o + 1] = tostring(k) .. "=" .. tostring(t[k]) end
  end
  return concat(o, sep)
end)
define(table, "serialize", serialize)
define(table, "tofile", function(name, t, n)
  local f = io.open(name, "wb")
  if f then
    f:write(serialize(t, n), "\n")
    f:close()
  end
end)
define(table, "print", function(t, n) print(serialize(t, n)) end)
define(table, "setmetatableindex", setmetatablefield("__index"))
define(table, "setmetatablenewindex", setmetatablefield("__newindex"))
define(table, "setmetatablecall", setmetatablefield("__call"))

---------------------------------------------------------------------------
-- string

local function plainsplit(s, sep)
  local parts, from = {}, 1
  if sep == "" then return { s } end
  while true do
    local i, j = s:find(sep, from, true)
    if not i then
      parts[#parts + 1] = s:sub(from)
      return parts
    end
    parts[#parts + 1] = s:sub(from, i - 1)
    from = j + 1
  end
end

define(string, "split", function(s, sep) return plainsplit(s, sep or " ") end)
define(string, "strip", function(s) return (s:gsub("^[ \t]+", ""):gsub("[ \t]+$", "")) end)
define(string, "fullstrip", function(s) return (s:gsub("^%s+", ""):gsub("%s+$", "")) end)
define(string, "is_empty", function(s) return not s or s:find("^ *$") ~= nil end)
define(string, "splitlines", function(s)
  local lines = {}
  for line in (s:gsub("\r\n", "\n"):gsub("\r", "\n") .. "\n"):gmatch("(.-)\n") do
    lines[#lines + 1] = line
  end
  if s:find("[\r\n]$") then lines[#lines] = nil end
  return lines
end)
define(string, "totable", function(s)
  local t = {}
  for c in s:gmatch(utf8.charpattern) do t[#t + 1] = c end
  return t
end)
define(string, "quoted", function(s) return '"' .. s .. '"' end)
define(string, "unquoted", function(s)
  return (s:gsub('^"(.*)"$', "%1"):gsub("^'(.*)'$", "%1"))
end)
define(string, "count", function(s, what)
  local n, from = 0, 1
  while true do
    local i, j = s:find(what, from, true)
    if not i then return n end
    n, from = n + 1, j + 1
  end
end)
define(string, "limit", function(s, n, sentinel)
  sentinel = sentinel or "..."
  if #s > n then return s:sub(1, n - #sentinel) .. sentinel end
  return s
end)
define(string, "nospaces", function(s) return (s:gsub(" ", "")) end)
define(string, "escapedpattern", function(s) return (s:gsub("[%^%$%(%)%%%.%[%]%*%+%-%?]", "%%%0")) end)
define(string, "topattern", function(s)
  return (s:gsub("[%^%$%(%)%%%.%[%]%+%-%?]", "%%%0"):gsub("%*", ".*"))
end)
define(string, "is_boolean", function(s, default)
  if type(s) == "boolean" then return s end
  if s == "true" or s == "yes" or s == "on" or s == "t" then return true end
  if s == "false" or s == "no" or s == "off" or s == "f" then return false end
  return default
end)
define(_G, "toboolean", function(v) return v == true or v == "true" end)
define(string, "toboolean", function(s) return s == true or s == "true" end)

---------------------------------------------------------------------------
-- file

file = file or {}

local function basename(name) return (name:match("[^/\\]*$")) end
local function suffix(name) return basename(name):match("%.([^%.]*)$") or "" end
local function removesuffix(name)
  local b = basename(name)
  local i = b:find("%.[^%.]*$")
  if i then return name:sub(1, #name - #b + i - 1) end
  return name
end
local function dirname(name) return name:match("^(.*)[/\\]") or "" end

define(file, "basename", basename)
define(file, "nameonly", function(name) return removesuffix(basename(name)) end)
define(file, "suffix", suffix)
define(file, "extname", suffix)
define(file, "suffixonly", suffix)
define(file, "dirname", dirname)
define(file, "pathpart", dirname)
define(file, "removesuffix", removesuffix)
define(file, "replacesuffix", function(name, s) return removesuffix(name) .. "." .. s end)
define(file, "addsuffix", function(name, s, force)
  if suffix(name) == "" or force then return name .. "." .. s end
  return name
end)
define(file, "join", function(...)
  local parts = {}
  for i = 1, select("#", ...) do
    local p = select(i, ...)
    if p and p ~= "" then parts[#parts + 1] = p end
  end
  local s = concat(parts, "/")
  local lead = s:match("^/") and "/" or ""
  return lead .. (s:gsub("/+", "/"):gsub("^/", ""))
end)
define(file, "collapsepath", function(name)
  local lead = name:match("^/") and "/" or ""
  local out = {}
  for part in name:gmatch("[^/]+") do
    if part == ".." and #out > 0 and out[#out] ~= ".." then
      out[#out] = nil
    elseif part ~= "." then
      out[#out + 1] = part
    end
  end
  return lead .. concat(out, "/")
end)
define(file, "splitname", function(name)
  local path = name:match("^(.*[/\\])") or ""
  local b = basename(name)
  local s = b:match("%.([^%.]*)$") or ""
  return path, removesuffix(b), s
end)
define(file, "is_qualified_path", function(name)
  return name:find("^/") ~= nil or name:find("^%.%.?/") ~= nil or name:find("^%a:") ~= nil
end)
define(file, "splitpath", function(s) return plainsplit(s, ":") end)

local function is_readable(name)
  local mode = lfs.attributes(name, "mode")
  if mode ~= "file" then return false end
  local f = io.open(name, "rb")
  if f then f:close() return true end
  return false
end
-- Writable: an existing file or directory with the owner's write
-- permission, or a new file in such a directory.
local function is_writable(name)
  local permissions = lfs.attributes(name, "permissions")
  if permissions then return permissions:sub(2, 2) == "w" end
  local dir = dirname(name)
  if dir == "" then dir = "." end
  permissions = lfs.attributes(dir, "permissions")
  return permissions ~= nil and lfs.attributes(dir, "mode") == "directory"
    and permissions:sub(2, 2) == "w"
end
define(file, "is_readable", is_readable)
define(file, "isreadable", is_readable)
define(file, "is_writable", is_writable)
define(file, "iswritable", is_writable)

---------------------------------------------------------------------------
-- io

local function loaddata(name)
  local f = io.open(name, "rb")
  if not f then return end
  local data = f:read("a")
  f:close()
  return data
end
local function savedata(name, data, joiner)
  local f = io.open(name, "wb")
  if not f then return false end
  if type(data) == "table" then data = concat(data, joiner or "") end
  f:write(data or "")
  f:close()
  return true
end
define(io, "loaddata", loaddata)
define(io, "savedata", savedata)
define(file, "readdata", loaddata)
define(file, "savedata", savedata)
define(io, "exists", function(name)
  local f = io.open(name)
  if f then f:close() return true end
  return false
end)
define(io, "size", function(name)
  local f = io.open(name, "rb")
  if not f then return 0 end
  local n = f:seek("end")
  f:close()
  return n
end)
define(io, "readall", function(f) return f:read("a") end)

---------------------------------------------------------------------------
-- math

define(math, "round", function(x)
  if x < 0 then return -floor(-x + 0.5) end
  return floor(x + 0.5)
end)
define(math, "mod", function(a, b) return a % b end)
define(math, "div", function(a, b) return a // b end)
define(math, "odd", function(x) return x % 2 == 1 end)
define(math, "even", function(x) return x % 2 == 0 end)
define(math, "ceiling", math.ceil)
define(math, "sind", function(d) return math.sin(math.rad(d)) end)
define(math, "cosd", function(d) return math.cos(math.rad(d)) end)
define(math, "tand", function(d) return math.tan(math.rad(d)) end)

---------------------------------------------------------------------------
-- md5, url

-- LuaTeX's functions, bound now: lualibs, loaded later by a package,
-- makes md5.sumhexa and md5.sumHEXA md5.hex and md5.HEX (observed), so
-- calling them by name here would call these functions themselves, a
-- tail call that never ends.
define(md5, "hex", md5.sumhexa)
define(md5, "HEX", md5.sumHEXA)

url = url or {}
define(url, "escape", function(s)
  return (s:gsub("[^%w%-%._~/]", function(c) return format("%%%02X", byte(c)) end))
end)

---------------------------------------------------------------------------
-- utilities

utilities = utilities or {}
utilities.storage = utilities.storage or {}
define(utilities.storage, "allocate", function(t) return t or {} end)
utilities.parsers = utilities.parsers or {}
define(utilities.parsers, "settings_to_array", function(s)
  local t = {}
  if not s or s == "" then return t end
  for _, item in ipairs(plainsplit(s, ",")) do
    t[#t + 1] = (item:gsub("^%s+", ""):gsub("%s+$", ""))
  end
  return t
end)
define(utilities.parsers, "settings_to_hash", function(s, t)
  t = t or {}
  if not s or s == "" then return t end
  for _, item in ipairs(plainsplit(s, ",")) do
    item = item:gsub("^%s+", ""):gsub("%s+$", "")
    local k, v = item:match("^([^=]*)=(.*)$")
    if k then t[k] = v else t[item] = "" end
  end
  return t
end)

-- utilities.files: a reader of binary files (fonts), big-endian unless
-- the name ends in le. A file is read whole; positions count from 0.
utilities.files = utilities.files or {}
local files = utilities.files
local function bytes(f, n)
  local p = f.position
  f.position = p + n
  return byte(f.data, p + 1, p + n)
end
local function signed(v, bits)
  if v >= 1 << (bits - 1) then return v - (1 << bits) end
  return v
end
local function cardinal(f, n)
  local v = 0
  local b = { bytes(f, n) }
  for i = 1, n do v = (v << 8) | (b[i] or 0) end
  return v
end
local function cardinal_le(f, n)
  local v = 0
  local b = { bytes(f, n) }
  for i = n, 1, -1 do v = (v << 8) | (b[i] or 0) end
  return v
end

define(files, "open", function(name)
  local data = loaddata(name)
  if data then return { data = data, position = 0, name = name } end
  return nil
end)
define(files, "close", function(f) f.data = nil end)
define(files, "size", function(f) return #f.data end)
define(files, "getsize", function(f) return #f.data end)
define(files, "getposition", function(f) return f.position end)
define(files, "setposition", function(f, p) f.position = p end)
define(files, "skipposition", function(f, n) f.position = f.position + n end)
define(files, "skip", function(f, n) f.position = f.position + (n or 1) end)
define(files, "skipshort", function(f, n) f.position = f.position + 2 * (n or 1) end)
define(files, "skiplong", function(f, n) f.position = f.position + 4 * (n or 1) end)
define(files, "look", function(f, n)
  return f.data:sub(f.position + 1, f.position + n)
end)
local function readstring(f, n)
  n = n or 1
  local s = f.data:sub(f.position + 1, f.position + n)
  f.position = f.position + n
  return s
end
define(files, "readstring", readstring)
define(files, "readchar", function(f) return readstring(f, 1) end)
define(files, "readtag", function(f) return readstring(f, 4) end)
define(files, "readbyte", function(f) return (bytes(f, 1)) end)
define(files, "readbytes", bytes)
define(files, "readcardinal1", function(f) return cardinal(f, 1) end)
define(files, "readcardinal2", function(f) return cardinal(f, 2) end)
define(files, "readcardinal3", function(f) return cardinal(f, 3) end)
define(files, "readcardinal4", function(f) return cardinal(f, 4) end)
define(files, "readcardinal2le", function(f) return cardinal_le(f, 2) end)
define(files, "readcardinal3le", function(f) return cardinal_le(f, 3) end)
define(files, "readcardinal4le", function(f) return cardinal_le(f, 4) end)
define(files, "readsignedbyte", function(f) return signed(cardinal(f, 1), 8) end)
define(files, "readinteger1", function(f) return signed(cardinal(f, 1), 8) end)
define(files, "readinteger2", function(f) return signed(cardinal(f, 2), 16) end)
define(files, "readinteger3", function(f) return signed(cardinal(f, 3), 24) end)
define(files, "readinteger4", function(f) return signed(cardinal(f, 4), 32) end)
define(files, "readinteger2le", function(f) return signed(cardinal_le(f, 2), 16) end)
define(files, "readinteger3le", function(f) return signed(cardinal_le(f, 3), 24) end)
define(files, "readinteger4le", function(f) return signed(cardinal_le(f, 4), 32) end)
define(files, "readfixed2", function(f) return signed(cardinal(f, 2), 16) / 0x100 end)
define(files, "readfixed4", function(f) return signed(cardinal(f, 4), 32) / 0x10000 end)
define(files, "read2dot14", function(f) return signed(cardinal(f, 2), 16) / 0x4000 end)
local function table_of(read)
  return function(f, n, b)
    local t = {}
    for i = 1, n do t[i] = read(f, b) end
    return t
  end
end
define(files, "readcardinaltable", table_of(cardinal))
define(files, "readintegertable", table_of(function(f, b) return signed(cardinal(f, b), 8 * b) end))
define(files, "readbytetable", function(f, n) return { bytes(f, n) } end)

-- The rest of lualibs: the first use of one of its names that is not
-- defined above loads the installed lualibs, whole, as lualatex has it
-- from the start (its names as listed by lualibs 2.76). Documents that do
-- not use it do not wait for it.
do
  local names = {
    { "_G", [[
      boolean combine config dimen dir functions gzip inspect logs lualibs
      modules number optionalrequire set setinspector statistics trackers
      xzip]] },
    { "table", [[
      allkeys are_equal collapsed collapsedhash combine compact derive
      deserialize drop fastserialize filtered getmetatablekey hashed
      identical is_simple_table load loweredkeys makeweak ordered
      orderedhash reverse_hash save setmetatableindices setmetatablekey
      sorted sortedhashonly sortedindexonly sparse strip tocsv tohandle
      toxml twowaymapper unnest values]] },
    { "string", [[
      autodouble autosingle booleanstring checkedsplit collapsespaces
      containsws escapedquotes formatter formatters itself longtostring
      nspaces optionalquoted quote replacenewlines splitup texnewlines
      tformat toHEX tobytes todec todimen tohex toutf tracedchar tracedchars
      unescapedquotes unquote utfpadd utfpadding valid wordsplitter]] },
    { "lpeg", [[
      UP UR US afterprefix anywhere append balancer beforesuffix
      checkedsplit containsws counter endstripper finder firstofsplit
      frontstripper instringchecker is_lpeg keeper oneof patterns print
      replacer secondofsplit setutfcasers split splitat splitter splitters
      stripper times tsplitat tsplitter utfchartabletopattern utfreplacer]] },
    { "io", [[
      ask bytes characters copydata fileseparator loadchunk loadlines
      newreader noflines pathseparator readnumber readstring]] },
    { "os", [[
      __getenv__ __setenv__ binsuffix binsuffixes bits converttime env
      fulltime isleapyear launch libsuffix localtime newline nofdays now
      pipeto platform resultof runtime setexitcode sleep timezone today uuid
      validdate weekday where which]] },
    { "lfs", [[
      isfound mkdirs modification walkdir]] },
    { "math", [[
      initialseed]] },
    { "md5", [[
      dec]] },
    { "number", [[
      basepoints bytetodecimal compactfloat decimaltobyte dimenfactors
      formatted formattedfloat idiv maxdimen nubasepoints nupoints percent
      points signed sparseexponent splitdimen to16dot16 tobasepoints
      tobitstring tocentimeters tociceros todidots todimen toediths
      toevenhex toinches tomillimeters tonumberf tonumberg topicas topoints
      toscaled toscaledpoints totoves valid]] },
    { "file", [[
      checksum collapse_path copy expandname is_rootbased_path joinpath
      loadchecksum nametotable needs_updating needsupdating reslash
      robustname savechecksum size split_path splitbase strip suffixes
      suffixesonly syncmtimes withinbase]] },
    { "url", [[
      addscheme barepath construct decode encode filename hashed hasscheme
      query split toquery unescape unescapeget]] },
    { "set", [[
      contains create tolist tonumber totable]] },
    { "utf", [[
      chrlen count filetype is_valid length magic remapper replacer split
      splitlines subtituter tocodes toeight toentities totable toutf32string
      ustring utf16_to_utf8_be utf16_to_utf8_be_t utf16_to_utf8_le
      utf16_to_utf8_le_t utf16_to_utf8_t utf32_to_utf8_be utf32_to_utf8_be_t
      utf32_to_utf8_le utf32_to_utf8_le_t utf32_to_utf8_t utf8_to_utf16
      utf8_to_utf16_be utf8_to_utf16_le utf8_to_utf8_t xstring]] },
    { "utilities", [[
      debugger json lua stacker streams strings tables templates zipfiles]] },
    { "utilities.parsers", [[
      add_settings_to_array arguments_to_table array_to_string csvsplitter
      getparameters groupedsplitat hash_to_string hashes iterator
      keq_to_hash listitem make_settings_to_hash_pattern mergehashes
      options_to_array options_to_hash patterns process_stripped_settings
      rfc4180splitter runtime settings_to_array_obey_fences
      settings_to_array_with_repeat settings_to_hash_colon_too
      settings_to_hash_strict settings_to_hash_tolerant settings_to_numbers
      settings_to_set simple_hash_to_string splitmethod splitthousands
      stepper stripped_settings_to_array totime unittotex unittoxml]] },
    { "utilities.files", [[
      readcardinal readinteger writebyte writecardinal2 writecardinal4
      writestring]] },
  }
  local hooked = {}
  local function load_lualibs()
    for t in next, hooked do
      if getmetatable(t) == hooked[t] then setmetatable(t, nil) end
    end
    hooked = {}
    if not package.loaded["lualibs"] then pcall(require, "lualibs") end
  end
  for _, entry in ipairs(names) do
    local t = _G
    for part in entry[1]:gmatch("[^._]+") do
      if entry[1] ~= "_G" then t = type(t) == "table" and rawget(t, part) or nil end
    end
    if type(t) == "table" and not getmetatable(t) then
      local pending = {}
      for name in entry[2]:gmatch("%S+") do pending[name] = true end
      hooked[t] = { __index = function(self, name)
        if pending[name] then
          load_lualibs()
          return rawget(self, name)
        end
      end }
      setmetatable(t, hooked[t])
    end
  end
end
