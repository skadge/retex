-- socket, luasocket's Lua layer over socket.core, written for retex after
-- luasocket's reference manual and observed texlua behaviour (`socket` is
-- `socket.core`; `try` raises a table holding the message, which
-- `protect` returns); no luasocket code was read.
local s = require("socket.core")
local ltn12 = require("ltn12")

s.BLOCKSIZE = ltn12.BLOCKSIZE

function s.newtry(finalizer)
  return function(...)
    local ok = ...
    if ok then return ... end
    if finalizer then pcall(finalizer) end
    error({ (select(2, ...)) }, 0)
  end
end

s.try = s.newtry()

function s.protect(f)
  return function(...)
    local r = table.pack(pcall(f, ...))
    if r[1] then return table.unpack(r, 2, r.n) end
    if type(r[2]) == "table" then return nil, r[2][1] end
    error(r[2], 0)
  end
end

local function connect(create)
  return function(address, port, laddress, lport)
    local sock, err = create()
    if not sock then return nil, err end
    if laddress then
      local ok, e = sock:bind(laddress, lport or 0)
      if not ok then sock:close() return nil, e end
    end
    local ok, e = sock:connect(address, port)
    if not ok then sock:close() return nil, e end
    return sock
  end
end
s.connect = connect(s.tcp)
s.connect4 = connect(s.tcp4)
s.connect6 = connect(s.tcp6)

function s.bind(host, port, backlog)
  local sock, err = s.tcp()
  if not sock then return nil, err end
  sock:setoption("reuseaddr", true)
  local ok, e = sock:bind(host, port)
  if not ok then sock:close() return nil, e end
  ok, e = sock:listen(backlog)
  if not ok then sock:close() return nil, e end
  return sock
end

-- A function calling the table's entry named by its first argument; a
-- first argument that is not a string goes, with the rest, to `default`.
function s.choose(t)
  return function(name, ...)
    local args = table.pack(...)
    if type(name) ~= "string" then
      args = table.pack(name, ...)
      name = "default"
    end
    local f = t[name]
    if not f then error("unknown key (" .. tostring(name) .. ")", 3) end
    return f(table.unpack(args, 1, args.n))
  end
end

s.sinkt = {}
s.sinkt["close-when-done"] = function(sock)
  return setmetatable({ getfd = function() return sock:getfd() end,
    dirty = function() return sock:dirty() end }, {
    __call = function(_, chunk)
      if not chunk then sock:close() return 1 end
      return sock:send(chunk)
    end })
end
s.sinkt["keep-open"] = function(sock)
  return setmetatable({ getfd = function() return sock:getfd() end,
    dirty = function() return sock:dirty() end }, {
    __call = function(_, chunk)
      if chunk then return sock:send(chunk) end
      return 1
    end })
end
s.sinkt["http-chunked"] = function(sock)
  return setmetatable({ getfd = function() return sock:getfd() end,
    dirty = function() return sock:dirty() end }, {
    __call = function(_, chunk)
      if not chunk then return sock:send("0\r\n\r\n") end
      return sock:send(string.format("%X\r\n", #chunk) .. chunk .. "\r\n")
    end })
end
s.sinkt["default"] = s.sinkt["keep-open"]
s.sink = s.choose(s.sinkt)

s.sourcet = {}
s.sourcet["by-length"] = function(sock, length)
  return setmetatable({ getfd = function() return sock:getfd() end,
    dirty = function() return sock:dirty() end }, {
    __call = function()
      if length <= 0 then return nil end
      local chunk, err = sock:receive(math.min(s.BLOCKSIZE, length))
      if err then return nil, err end
      length = length - #chunk
      return chunk
    end })
end
s.sourcet["until-closed"] = function(sock)
  local done = false
  return setmetatable({ getfd = function() return sock:getfd() end,
    dirty = function() return sock:dirty() end }, {
    __call = function()
      if done then return nil end
      local chunk, err, partial = sock:receive(s.BLOCKSIZE)
      if not err then return chunk end
      if err == "closed" then
        sock:close()
        done = true
        return partial
      end
      return nil, err
    end })
end
s.sourcet["http-chunked"] = function(sock)
  return setmetatable({ getfd = function() return sock:getfd() end,
    dirty = function() return sock:dirty() end }, {
    __call = function()
      local line, err = sock:receive()
      if err then return nil, err end
      local size = tonumber((string.gsub(line, ";.*", "")), 16)
      if not size then return nil, "invalid chunk size" end
      if size > 0 then
        local chunk, e = sock:receive(size)
        if e then return nil, e end
        sock:receive()
        return chunk
      end
      -- The trailer, up to an empty line.
      repeat line, err = sock:receive() until err or line == ""
      return nil, err
    end })
end
s.sourcet["default"] = s.sourcet["until-closed"]
s.source = s.choose(s.sourcet)

function s.__unload() end

return s
