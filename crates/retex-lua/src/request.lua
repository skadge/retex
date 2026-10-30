-- luaotfload's parser of font requests, luaotfload.parsers.font_request:
-- an LPeg pattern whose match is the request as a table (luatexja reads
-- the features asked for from it). The table's shape was observed in
-- lualatex (luaotfload 3.29):
--   "file:F.otf(2)/B:-kern;jfm=ujis;f=x,y" gives
--   { lookup = "file", name = "F.otf", sub = 3, modifiers = { "b" },
--     features = { kern = false, jfm = "ujis", f = "x", y = true } }
-- `lookup` is "file", "name", "path" ([...]) or "anon"; an anonymous
-- request's name ends at the first colon; values stay strings ("false"
-- too); "{...}" values lose their braces; the empty request gives nil.
local function parse(s)
  if s == "" then return nil end
  local t = { modifiers = {} }
  local rest
  local function name_part(n)
    local base, sub = n:match("^(.-)%((%d+)%)$")
    if base then n = base; t.sub = tonumber(sub) + 1 end
    local m = n:match("^[^/]*(/.*)$")
    if m then
      for x in m:gmatch("/([^/]*)") do t.modifiers[#t.modifiers + 1] = x:lower() end
      n = n:match("^([^/]*)")
    end
    return n
  end
  local bracket = s:match("^%[(.-)%]")
  if bracket then
    t.lookup, t.name = "path", bracket
    rest = s:sub(#bracket + 3)
    rest = rest:match("^:(.*)$") or (rest ~= "" and rest) or nil
  else
    local prefix, after = s:match("^(%a+):(.*)$")
    local body = after
    if prefix == "file" or prefix == "name" then
      t.lookup = prefix
    else
      t.lookup, body = "anon", s
    end
    local n, r = body:match("^([^:]*):(.*)$")
    t.name = name_part(n or body)
    rest = r
  end
  if rest and rest ~= "" then
    local f = {}
    local i, len = 1, #rest
    local function upto(j, set)
      while j <= len and not rest:sub(j, j):match(set) do j = j + 1 end
      return j
    end
    while i <= len do
      local c = rest:sub(i, i)
      if c == ";" or c == "," or c == "}" then
        i = i + 1
      elseif c == "+" or c == "-" then
        local j = upto(i + 1, "[;,]")
        f[rest:sub(i + 1, j - 1)] = c == "+"
        i = j
      else
        local j = upto(i, "[;,=]")
        local key = rest:sub(i, j - 1)
        if rest:sub(j, j) == "=" then
          if rest:sub(j + 1, j + 1) == "{" then
            local depth, k = 0, j + 1
            repeat
              local ch = rest:sub(k, k)
              if ch == "{" then depth = depth + 1 elseif ch == "}" then depth = depth - 1 end
              k = k + 1
            until depth == 0 or k > len
            f[key] = rest:sub(j + 2, k - 2)
            j = k
          else
            local k = upto(j + 1, "[;,]")
            f[key] = rest:sub(j + 1, k - 1)
            j = k
          end
        else
          f[key] = true
        end
        i = j
      end
    end
    t.features = f
  end
  return t
end
return {
  font_request = lpeg.Cmt(lpeg.P(true), function(s)
    local t = parse(s)
    if t then return #s + 1, t end
    return false
  end),
}
