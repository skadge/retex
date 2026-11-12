-- socket.url, luasocket's URL functions, written for retex after
-- luasocket's reference manual, RFC 2396 and observed texlua behaviour
-- (`escape` keeps letters, digits and "_" only, in lower-case hex; ports
-- stay strings); no luasocket code was read.
local M = { _VERSION = "URL 1.0.3", _NAME = "socket.url", _PACKAGE = "socket." }
M._M = M

function M.escape(s)
  return (string.gsub(s, "([^%w_])", function(c)
    return string.format("%%%02x", string.byte(c))
  end))
end

function M.unescape(s)
  return (string.gsub(s, "%%(%x%x)", function(h)
    return string.char(tonumber(h, 16))
  end))
end

-- A path segment's escaping keeps the characters RFC 2396 allows in it.
local function escape_segment(s)
  return (string.gsub(s, "([^%w%-_%.!~%*'%(%):@&=%+%$,])", function(c)
    return string.format("%%%02x", string.byte(c))
  end))
end

function M.parse(url, default)
  local parsed = {}
  for k, v in pairs(default or {}) do parsed[k] = v end
  if not url or url == "" then return nil, "invalid url" end
  url = string.gsub(url, "#(.*)$", function(f) parsed.fragment = f return "" end)
  url = string.gsub(url, "^([%w][%w%+%-%.]*)%:", function(s) parsed.scheme = s return "" end)
  url = string.gsub(url, "^//([^/]*)", function(a) parsed.authority = a return "" end)
  url = string.gsub(url, "%?(.*)", function(q) parsed.query = q return "" end)
  url = string.gsub(url, "%;(.*)", function(p) parsed.params = p return "" end)
  if url ~= "" then parsed.path = url end
  local authority = parsed.authority
  if not authority then return parsed end
  authority = string.gsub(authority, "^([^@]*)@", function(u) parsed.userinfo = u return "" end)
  authority = string.gsub(authority, ":([^:%]]*)$", function(p) parsed.port = p return "" end)
  if authority ~= "" then
    parsed.host = string.match(authority, "^%[(.+)%]$") or authority
  end
  local userinfo = parsed.userinfo
  if not userinfo then return parsed end
  userinfo = string.gsub(userinfo, ":([^:]*)$", function(p) parsed.password = p return "" end)
  parsed.user = userinfo
  return parsed
end

function M.build(parsed)
  local url = parsed.path or ""
  if parsed.segment then url = M.build_path(parsed.segment) end
  if parsed.params then url = url .. ";" .. parsed.params end
  if parsed.query then url = url .. "?" .. parsed.query end
  local authority = parsed.authority
  if parsed.host then
    authority = parsed.host
    if string.find(authority, ":") then authority = "[" .. authority .. "]" end
    if parsed.port then authority = authority .. ":" .. tostring(parsed.port) end
    local userinfo = parsed.userinfo
    if parsed.user then
      userinfo = parsed.user
      if parsed.password then userinfo = userinfo .. ":" .. parsed.password end
    end
    if userinfo then authority = userinfo .. "@" .. authority end
  end
  if authority then url = "//" .. authority .. url end
  if parsed.scheme then url = parsed.scheme .. ":" .. url end
  if parsed.fragment then url = url .. "#" .. parsed.fragment end
  return url
end

-- The relative path `rel` against the base path `base`, with "." and
-- ".." segments removed.
local function absolute_path(base, rel)
  if string.sub(rel, 1, 1) == "/" then return rel end
  local path = string.gsub(base, "[^/]*$", "") .. rel
  local n
  repeat path, n = string.gsub(path, "/%./", "/") until n == 0
  path = string.gsub(path, "^%./", "")
  repeat
    path, n = string.gsub(path, "([^/]*)/%.%./", function(seg)
      if seg ~= ".." then return "" end
    end, 1)
  until n == 0
  path = string.gsub(path, "/%.$", "/")
  path = string.gsub(path, "([^/]*)/%.%.$", function(seg)
    if seg ~= ".." then return "" end
  end)
  return path
end

function M.absolute(base_url, relative_url)
  local base = type(base_url) == "table" and base_url or M.parse(base_url)
  local rel = M.parse(relative_url)
  if not base then return relative_url end
  if not rel then return M.build(base) end
  if rel.scheme then return relative_url end
  rel.scheme = base.scheme
  if not rel.authority then
    rel.authority = base.authority
    if not rel.path then
      rel.path = base.path
      if not rel.params then
        rel.params = base.params
        if not rel.query then rel.query = base.query end
      end
    else
      rel.path = absolute_path(base.path or "", rel.path)
    end
  end
  return M.build(rel)
end

function M.parse_path(path)
  local parsed = {}
  path = path or ""
  string.gsub(path, "([^/]+)", function(s) parsed[#parsed + 1] = M.unescape(s) end)
  if string.sub(path, 1, 1) == "/" then parsed.is_absolute = 1 end
  if #path > 0 and string.sub(path, -1) == "/" then parsed.is_directory = 1 end
  return parsed
end

function M.build_path(parsed, unsafe)
  local parts = {}
  for i = 1, #parsed do
    parts[i] = unsafe and parsed[i] or escape_segment(parsed[i])
  end
  local path = table.concat(parts, "/")
  if #parsed > 0 then
    if parsed.is_directory then path = path .. "/" end
    if parsed.is_absolute then path = "/" .. path end
  end
  return path
end

return M
