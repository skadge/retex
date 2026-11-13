-- socket.http, luasocket's HTTP client, written for retex after
-- luasocket's reference manual and RFC 7230: plain HTTP/1.1 (no TLS),
-- bodies by length, chunked or until closed, redirections followed for
-- GET and HEAD; no luasocket code was read.
local socket = require("socket")
local ltn12 = require("ltn12")
local url = require("socket.url")
local headers = require("socket.headers")

local M = { _NAME = "socket.http", _PACKAGE = "socket." }
M._M = M
M.TIMEOUT = 60
M.USERAGENT = socket._VERSION
M.PORT = 80

local function canonic(name)
  return headers.canonic[name] or (string.gsub(name, "(%w)(%w*)", function(a, b)
    return string.upper(a) .. b
  end))
end

-- The response's headers, with lower-case names; repeated ones joined.
local function receive_headers(sock)
  local h = {}
  local line, err = sock:receive()
  local name, value
  while line ~= "" do
    if err then return nil, err end
    local n, v = string.match(line, "^([^%s:]+)%s*:%s*(.*)$")
    if n then
      name, value = string.lower(n), v
      h[name] = h[name] and (h[name] .. ", " .. value) or value
    elseif name and string.match(line, "^%s") then
      h[name] = h[name] .. " " .. string.gsub(line, "^%s+", "")
    else
      return nil, "malformed response headers"
    end
    line, err = sock:receive()
  end
  return h
end

local function request_once(req)
  local u = url.parse(req.url, { port = tostring(M.PORT), path = "/" })
  if not u or not u.host then return nil, "invalid url" end
  if u.scheme and u.scheme ~= "http" then
    return nil, "unsupported scheme '" .. u.scheme .. "'"
  end
  local host, port = u.host, tonumber(u.port)
  if req.proxy or M.PROXY then
    local p = url.parse(req.proxy or M.PROXY, { port = tostring(M.PORT) })
    host, port = p.host, tonumber(p.port)
  end
  local sock, err = (req.create or socket.tcp)()
  if not sock then return nil, err end
  sock:settimeout(M.TIMEOUT)
  local ok, e = sock:connect(host, port)
  if not ok then sock:close() return nil, e end
  local target = (req.proxy or M.PROXY) and req.url
    or url.build({ path = u.path, params = u.params, query = u.query })
  local h = {
    ["user-agent"] = M.USERAGENT,
    ["host"] = string.gsub(u.authority, "^.-@", ""),
    ["connection"] = "close, TE",
    ["te"] = "trailers",
  }
  if u.user and u.password then
    h["authorization"] = "Basic " .. (require("mime").b64(u.user .. ":" .. u.password))
  end
  for k, v in pairs(req.headers or {}) do h[string.lower(k)] = v end
  local lines = { string.format("%s %s HTTP/1.1", req.method or "GET", target) }
  for k, v in pairs(h) do lines[#lines + 1] = canonic(k) .. ": " .. v end
  ok, e = sock:send(table.concat(lines, "\r\n") .. "\r\n\r\n")
  if not ok then sock:close() return nil, e end
  if req.source then
    local chunked = not h["content-length"]
    local sink = socket.sink(chunked and "http-chunked" or "keep-open", sock)
    ok, e = ltn12.pump.all(req.source, sink, req.step)
    if not ok then sock:close() return nil, e end
  end
  -- Informational responses (1xx) are skipped with their headers.
  local status
  while true do
    status, e = sock:receive()
    if not status then sock:close() return nil, e end
    if not string.match(status, "^HTTP/%d*%.?%d* 1%d%d") then break end
    receive_headers(sock)
  end
  local code = tonumber(string.match(status, "^HTTP/%d*%.?%d* (%d%d%d)"))
  if not code then sock:close() return nil, "invalid status line" end
  local rh, he = receive_headers(sock)
  if not rh then sock:close() return nil, he end
  return { sock = sock, code = code, headers = rh, status = status, u = u }
end

local function body_source(r, method)
  local sock, h = r.sock, r.headers
  if method == "HEAD" or r.code == 204 or r.code == 304 or (r.code >= 100 and r.code < 200) then
    sock:close()
    return ltn12.source.empty()
  end
  local te = h["transfer-encoding"]
  if te and te ~= "identity" then
    local src = socket.source("http-chunked", sock)
    return function()
      local c, e = src()
      if not c then sock:close() end
      return c, e
    end
  end
  if h["content-length"] then
    local src = socket.source("by-length", sock, tonumber(h["content-length"]))
    return function()
      local c, e = src()
      if not c then sock:close() end
      return c, e
    end
  end
  return socket.source("until-closed", sock)
end

local function trequest(req, depth)
  local r, err = request_once(req)
  if not r then return nil, err end
  local method = req.method or "GET"
  local location = r.headers["location"]
  if req.redirect ~= false and location and (method == "GET" or method == "HEAD")
    and (r.code == 301 or r.code == 302 or r.code == 303 or r.code == 307 or r.code == 308)
    and (depth or 0) < 5 then
    r.sock:close()
    local again = {}
    for k, v in pairs(req) do again[k] = v end
    again.url = url.absolute(req.url, location)
    return trequest(again, (depth or 0) + 1)
  end
  local ok, e = ltn12.pump.all(body_source(r, method), req.sink or ltn12.sink.null(), req.step)
  if not ok then return nil, e end
  return 1, r.code, r.headers, r.status
end

function M.request(reqt, body)
  if type(reqt) == "string" then
    local t = {}
    local req = { url = reqt, sink = ltn12.sink.table(t) }
    if body then
      req.method = "POST"
      req.source = ltn12.source.string(body)
      req.headers = { ["content-length"] = tostring(#body),
        ["content-type"] = "application/x-www-form-urlencoded" }
    end
    local ok, code, h, status = trequest(req)
    if not ok then return nil, code end
    return table.concat(t), code, h, status
  end
  return trequest(reqt)
end

return M
