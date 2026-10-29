-- Prints the figures of an mplib run: luatex --luaonly dump.lua file.mp [scaled|double]
local src = io.open(arg[1]):read("a")
local mp = mplib.new{ math_mode = arg[2] or "scaled", job_name = "fig" }
local function fmt(v)
  if type(v) == "number" then return string.format("%.17g", v) end
  return tostring(v)
end
local function sorted(t)
  local keys = {}
  for k in pairs(t) do if type(k) ~= "number" then keys[#keys+1] = k end end
  table.sort(keys)
  return keys
end
local function dumpknots(name, t)
  if not t then print("  " .. name .. " = nil") return end
  local s = "  " .. name .. ":"
  for _, k in ipairs(sorted(t)) do s = s .. " " .. k .. "=" .. fmt(t[k]) end
  print(s)
  for _, kn in ipairs(t) do
    local l = "   "
    for _, k in ipairs(sorted(kn)) do l = l .. " " .. k .. "=" .. fmt(kn[k]) end
    print(l)
  end
end
local function arr(t)
  local a = {}
  for _, y in ipairs(t) do a[#a+1] = fmt(y) end
  return "{" .. table.concat(a, ",") .. "}"
end
local r = mp:execute(src)
print("status " .. r.status)
for i, fig in ipairs(r.fig or {}) do
  local bb = fig:boundingbox()
  print("fig " .. i .. " bbox=" .. arr(bb) .. " charcode=" .. fmt(fig:charcode())
    .. " width=" .. fmt(fig:width()) .. " height=" .. fmt(fig:height()) .. " depth=" .. fmt(fig:depth())
    .. " italcorr=" .. fmt(fig:italcorr()) .. " filename=" .. fig:filename())
  for j, o in ipairs(fig:objects()) do
    print(" obj " .. j .. " " .. o.type)
    for _, f in ipairs(mplib.fields(o)) do
      local v = o[f]
      if f == "path" or f == "htap" or f == "pen" then dumpknots(f, v)
      elseif f == "dash" and v then print("  dash: dashes=" .. arr(v.dashes) .. " offset=" .. fmt(v.offset))
      elseif type(v) == "table" then print("  " .. f .. " = " .. arr(v))
      elseif f ~= "type" then print("  " .. f .. " = " .. fmt(v)) end
    end
    if o.pen then
      local pi = mplib.pen_info(o)
      local s = "  pen_info:"
      for _, k in ipairs{"width","sx","rx","ry","sy","tx","ty"} do s = s .. " " .. k .. "=" .. fmt(pi[k]) end
      print(s)
    end
  end
end
print("--term--")
io.write(r.term or "")
