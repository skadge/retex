-- mime and mime.core, LuaTeX's (luasocket's) MIME encodings, written for
-- retex after luasocket's documentation and observed texlua behaviour
-- (`b64("hel", "lo")` is "aGVs", "lo"; `wrp(4, "abcdefghij")` breaks
-- after "abcd" and leaves 70 columns); no luasocket code was read.
local ltn12 = require("ltn12")

local core = { _VERSION = "MIME 1.0.3" }
local CRLF = "\r\n"
local ALPHA = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/"
local VALUE = {}
for i = 1, 64 do VALUE[string.byte(ALPHA, i)] = i - 1 end

local function enc3(a, b, c)
  local n = (a << 16) | ((b or 0) << 8) | (c or 0)
  return string.sub(ALPHA, (n >> 18) + 1, (n >> 18) + 1)
      .. string.sub(ALPHA, ((n >> 12) & 63) + 1, ((n >> 12) & 63) + 1)
      .. (b and string.sub(ALPHA, ((n >> 6) & 63) + 1, ((n >> 6) & 63) + 1) or "=")
      .. (c and string.sub(ALPHA, (n & 63) + 1, (n & 63) + 1) or "=")
end

-- Base64 of `c .. d` in groups of three bytes, and what is left; with no
-- `d`, the rest too, padded.
function core.b64(c, d)
  if c == nil then return nil, nil end
  local s = c .. (d or "")
  local full = #s - #s % 3
  local out = {}
  for i = 1, full, 3 do out[#out + 1] = enc3(string.byte(s, i, i + 2)) end
  local rest = string.sub(s, full + 1)
  if d == nil then
    if #rest > 0 then out[#out + 1] = enc3(string.byte(rest, 1, #rest)) end
    local a = table.concat(out)
    if a == "" then return nil, nil end
    return a, nil
  end
  return table.concat(out), rest
end

-- The bytes of base64 `c .. d` (other characters skipped), in groups of
-- four, and the rest; with no `d`, a rest is dropped.
function core.unb64(c, d)
  if c == nil then return nil, nil end
  local s = c .. (d or "")
  local out, group = {}, {}
  local rest_start = 1
  for i = 1, #s do
    local ch = string.byte(s, i)
    if VALUE[ch] or ch == 61 then
      group[#group + 1] = ch
      if #group == 4 then
        local v = {}
        for k = 1, 4 do v[k] = VALUE[group[k]] end
        local n = ((v[1] or 0) << 18) | ((v[2] or 0) << 12) | ((v[3] or 0) << 6) | (v[4] or 0)
        out[#out + 1] = string.char((n >> 16) & 255)
        if v[3] then out[#out + 1] = string.char((n >> 8) & 255) end
        if v[4] then out[#out + 1] = string.char(n & 255) end
        group = {}
        rest_start = i + 1
      end
    end
  end
  local a = table.concat(out)
  if d == nil then
    if a == "" then return nil, nil end
    return a, nil
  end
  return a, string.sub(s, rest_start)
end

-- Text broken into lines of `length` columns (76), `n` columns left on
-- the current one; with no text, a line break if the line is not empty.
-- The count comes back as a float, as texlua gives it (`70.0`).
function core.wrp(n, c, length)
  length = (length or 76) + 0.0
  n = n + 0.0
  if c == nil then
    if n < length then return CRLF, length end
    return nil, length
  end
  local out = {}
  for i = 1, #c do
    local ch = string.sub(c, i, i)
    if ch == "\r" then
    elseif ch == "\n" then
      out[#out + 1] = CRLF
      n = length
    else
      if n <= 0 then
        out[#out + 1] = CRLF
        n = length
      end
      out[#out + 1] = ch
      n = n - 1
    end
  end
  return table.concat(out), n
end

-- Line breaks (CR LF, LF CR, CR, LF) made `marker` (CR LF); `ctx` the
-- last break character seen (0: none).
function core.eol(ctx, c, marker)
  marker = marker or CRLF
  if c == nil then return nil, 0 end
  local out = {}
  for i = 1, #c do
    local b = string.byte(c, i)
    if b == 13 or b == 10 then
      if ctx ~= 0 and ctx ~= b then
        ctx = 0
      else
        out[#out + 1] = marker
        ctx = b
      end
    else
      out[#out + 1] = string.char(b)
      ctx = 0
    end
  end
  return table.concat(out), ctx
end

-- SMTP's dot stuffing: a "." at the start of a line doubled; `m` the
-- state (2 at the start of a line).
function core.dot(m, c)
  if c == nil then return nil, 2 end
  local out = {}
  for i = 1, #c do
    local ch = string.sub(c, i, i)
    if m == 2 and ch == "." then out[#out + 1] = "." end
    out[#out + 1] = ch
    if ch == "\r" then m = 1 elseif ch == "\n" and m == 1 then m = 2 else m = 0 end
  end
  return table.concat(out), m
end

local function qp_safe(b)
  return (b >= 33 and b <= 60) or (b >= 62 and b <= 126)
end

-- Quoted-printable of `c .. d` (`marker` the encoded line break); the
-- rest is what may still need the next chunk (a trailing CR or space).
function core.qp(c, d, marker)
  if c == nil then return nil, nil end
  marker = marker or CRLF
  local s = c .. (d or "")
  local out = {}
  local i = 1
  local stop = d == nil and #s or #s - 1
  while i <= stop do
    local b = string.byte(s, i)
    if b == 13 and string.byte(s, i + 1) == 10 then
      out[#out + 1] = marker
      i = i + 2
    elseif qp_safe(b) then
      out[#out + 1] = string.char(b)
      i = i + 1
    elseif (b == 32 or b == 9) and i < #s and string.byte(s, i + 1) ~= 13 then
      out[#out + 1] = string.char(b)
      i = i + 1
    else
      out[#out + 1] = string.format("=%02X", b)
      i = i + 1
    end
  end
  if d == nil then
    local a = table.concat(out)
    if a == "" then return nil, nil end
    return a, nil
  end
  return table.concat(out), string.sub(s, i)
end

-- The bytes of quoted-printable `c .. d`: `=XX` decoded, soft line
-- breaks (`=` at the end of a line) removed.
function core.unqp(c, d)
  if c == nil then return nil, nil end
  local s = c .. (d or "")
  local out = {}
  local i = 1
  while i <= #s do
    local ch = string.sub(s, i, i)
    if ch == "=" then
      if i + 2 > #s and d ~= nil then break end
      local h = string.sub(s, i + 1, i + 2)
      if h == "\r\n" then
        i = i + 3
      elseif string.sub(s, i + 1, i + 1) == "\n" then
        i = i + 2
      elseif h:match("^%x%x$") then
        out[#out + 1] = string.char(tonumber(h, 16))
        i = i + 3
      else
        out[#out + 1] = ch
        i = i + 1
      end
    else
      out[#out + 1] = ch
      i = i + 1
    end
  end
  if d == nil then
    local a = table.concat(out)
    if a == "" then return nil, nil end
    return a, nil
  end
  return table.concat(out), string.sub(s, i)
end

-- Quoted-printable text broken into lines of `length` (76) columns with
-- soft breaks (`=`), `n` columns left; encoded `=XX` triples kept whole.
function core.qpwrp(n, c, length)
  length = (length or 76) + 0.0
  n = n + 0.0
  if c == nil then
    if n < length then return "=" .. CRLF, length end
    return nil, length
  end
  local out = {}
  local i = 1
  while i <= #c do
    local ch = string.sub(c, i, i)
    if ch == "\r" and string.sub(c, i + 1, i + 1) == "\n" then
      out[#out + 1] = CRLF
      n = length
      i = i + 2
    else
      local unit = ch == "=" and string.sub(c, i, i + 2) or ch
      if n <= #unit then
        out[#out + 1] = "=" .. CRLF
        n = length
      end
      out[#out + 1] = unit
      n = n - #unit
      i = i + #unit
    end
  end
  return table.concat(out), n
end

local mime = {}
for k, v in pairs(core) do mime[k] = v end
mime.encodet, mime.decodet, mime.wrapt = {}, {}, {}

mime.encodet["base64"] = function() return ltn12.filter.cycle(core.b64, "") end
mime.encodet["quoted-printable"] = function(mode)
  return ltn12.filter.cycle(core.qp, "", mode == "binary" and "=0D=0A" or CRLF)
end
mime.decodet["base64"] = function() return ltn12.filter.cycle(core.unb64, "") end
mime.decodet["quoted-printable"] = function() return ltn12.filter.cycle(core.unqp, "") end

local function text_wrap(length)
  length = length or 76
  return ltn12.filter.cycle(core.wrp, length, length)
end
mime.wrapt["text"] = text_wrap
mime.wrapt["base64"] = text_wrap
mime.wrapt["default"] = text_wrap
mime.wrapt["quoted-printable"] = function() return ltn12.filter.cycle(core.qpwrp, 76, 76) end

function mime.encode(name, opt) return mime.encodet[name](opt) end
function mime.decode(name, opt) return mime.decodet[name](opt) end
function mime.wrap(mode, length)
  if type(mode) ~= "string" then
    length = mode
    mode = "default"
  end
  return mime.wrapt[mode](length)
end
function mime.normalize(marker) return ltn12.filter.cycle(core.eol, 0, marker) end
function mime.stuff() return ltn12.filter.cycle(core.dot, 2) end

return mime, core
