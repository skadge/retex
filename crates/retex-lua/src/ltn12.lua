-- ltn12, LuaTeX's (luasocket's) sources, sinks, filters and pumps,
-- written for retex after luasocket's documentation (the reference
-- manual's LTN12 chapter) and observed texlua behaviour; no luasocket
-- code was read.
local M = { _VERSION = "LTN12 1.0.3", _NAME = "ltn12", BLOCKSIZE = 2048 }
M._M = M
M._PACKAGE = ""
M.filter, M.source, M.sink, M.pump = {}, {}, {}, {}

-- A filter from a low-level function `low(ctx, chunk, extra)` returning
-- the output and the new context.
function M.filter.cycle(low, ctx, extra)
  return function(chunk)
    local ret
    ret, ctx = low(ctx, chunk, extra)
    return ret
  end
end

-- Filters in a row: each one's output is the next one's input; at the
-- end (nil), each gets nil after what the previous one still gives.
function M.filter.chain(...)
  local fs = { ... }
  if #fs == 1 then return fs[1] end
  local function run(i, chunk)
    if i > #fs then return chunk end
    local f = fs[i]
    if chunk == nil then
      local out = {}
      local last = f(nil)
      if last ~= nil and last ~= "" then out[#out + 1] = run(i + 1, last) or "" end
      local tail = run(i + 1, nil)
      if tail ~= nil then out[#out + 1] = tail end
      if #out == 0 then return nil end
      return table.concat(out)
    end
    local r = f(chunk)
    if r == nil or r == "" then return "" end
    return run(i + 1, r)
  end
  return function(chunk) return run(1, chunk) end
end

function M.source.empty() return function() return nil end end

function M.source.error(err) return function() return nil, err end end

function M.source.string(s)
  if not s then return M.source.empty() end
  local i = 1
  return function()
    local chunk = string.sub(s, i, i + M.BLOCKSIZE - 1)
    i = i + M.BLOCKSIZE
    if chunk ~= "" then return chunk end
    return nil
  end
end

function M.source.file(handle, io_err)
  if not handle then return M.source.error(io_err or "unable to open file") end
  return function()
    local chunk = handle:read(M.BLOCKSIZE)
    if not chunk then handle:close() end
    return chunk
  end
end

-- A source whose chunks may push back what was not used.
function M.source.rewind(src)
  local pushed = {}
  return function(chunk)
    if chunk then
      pushed[#pushed + 1] = chunk
      return
    end
    if #pushed > 0 then return table.remove(pushed) end
    return src()
  end
end

-- A source that may answer `nil, newsource` to hand over to another.
function M.source.simplify(src)
  return function()
    local chunk, err = src()
    if chunk == nil and type(err) == "function" then
      src = err
      return src()
    end
    return chunk, err
  end
end

-- A source through filters (`source.chain(src, f1, f2, ...)`).
function M.source.chain(src, f, ...)
  if select("#", ...) > 0 then f = M.filter.chain(f, ...) end
  local done = false
  return function()
    if done then return nil end
    while true do
      local chunk, err = src()
      if err then return nil, err end
      local out = f(chunk)
      if chunk == nil then
        done = true
        if out == "" then return nil end
        return out
      end
      if out ~= nil and out ~= "" then return out end
    end
  end
end

function M.source.cat(...)
  local srcs = { ... }
  local i = 1
  return function()
    while i <= #srcs do
      local chunk, err = srcs[i]()
      if chunk then return chunk end
      if err then return nil, err end
      i = i + 1
    end
    return nil
  end
end

function M.sink.table(t)
  t = t or {}
  return function(chunk, err)
    if chunk then t[#t + 1] = chunk end
    return 1
  end, t
end

function M.sink.null() return function() return 1 end end

function M.sink.error(err) return function() return nil, err end end

function M.sink.file(handle, io_err)
  if not handle then return M.sink.error(io_err or "unable to open file") end
  return function(chunk, err)
    if not chunk then
      handle:close()
      return 1
    end
    return handle:write(chunk)
  end
end

function M.sink.simplify(snk)
  return function(chunk, err)
    local ret, new = snk(chunk, err)
    if not ret and type(new) == "function" then
      snk = new
      return 1
    end
    return ret, new
  end
end

-- A sink behind filters: `sink.chain(f1, f2, ..., sink)`, the last
-- argument the sink.
function M.sink.chain(f, snk, ...)
  if select("#", ...) > 0 then
    local args = { f, snk, ... }
    snk = table.remove(args)
    f = M.filter.chain(table.unpack(args))
  end
  return function(chunk, err)
    if chunk == nil then
      local out = f(nil)
      if out ~= nil and out ~= "" then
        local ok, e = snk(out)
        if not ok then return nil, e end
      end
      return snk(nil, err)
    end
    local out = f(chunk)
    if out ~= nil and out ~= "" then return snk(out, err) end
    return 1
  end
end

function M.pump.step(src, snk)
  local chunk, src_err = src()
  local ret, snk_err = snk(chunk, src_err)
  if chunk and ret then return 1 end
  return nil, src_err or snk_err
end

function M.pump.all(src, snk, step)
  step = step or M.pump.step
  while true do
    local ret, err = step(src, snk)
    if not ret then
      if err then return nil, err end
      return 1
    end
  end
end

return M
