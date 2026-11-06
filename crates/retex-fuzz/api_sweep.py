"""api_sweep.py ENGINE [OUT]: calls every function of the Lua libraries of
LuaTeX (node, tex, token, font, lang, pdf, ...) with a few unusual
arguments (none, nil, 0, -1, 2^31, 1e300, strings, a table, true, a
node, and pairs of them), each function in a run of its own under pcall, and
reports the runs that crash, hang or end in an internal error, with the
arguments of the last call. ENGINE is `luatex` or `retex` (the fuzz build,
else the release build; RETEX overrides). node.direct (unchecked by
design; API_SWEEP_DIRECT=1 adds it, for retex) and the functions that exit, write files, register callbacks or
run TeX code are left out. Results go to OUT (default api-sweep-ENGINE.txt).
"""
import os, subprocess, sys, tempfile

HERE = os.path.dirname(os.path.abspath(__file__))
ENGINE = sys.argv[1] if len(sys.argv) > 1 else "luatex"
OUT = sys.argv[2] if len(sys.argv) > 2 else f"api-sweep-{ENGINE}.txt"
if ENGINE == "retex":
    default = next((p for p in (os.path.join(HERE, "../../target", b, "retex") for b in ("fuzz", "release"))
                    if os.path.exists(p)), "retex")
    CMD = [os.path.abspath(os.environ.get("RETEX", default))]
else:
    CMD = ["luatex"]

LIST = r"""
local out = {}
local libs = { "node", "tex", "token", "font", "lang", "pdf", "status", "texio", "callback", "kpse",
  "img", "mplib", "fio", "sio", "unicode", "md5", "sha2", "epdf", "pdfe", "pdfscanner", "newtoken",
  "vf", "fontloader", "lpeg" }
for _, l in ipairs(libs) do
  local t = _G[l]
  if type(t) == "table" then
    for k, v in pairs(t) do
      if type(v) == "function" then out[#out+1] = l .. "." .. k end
    end
  end
end
if DIRECT then
  for k, v in pairs(node.direct) do
    if type(v) == "function" then out[#out+1] = "node.direct." .. k end
  end
end
table.sort(out)
local f = io.open("functions.txt", "w") f:write(table.concat(out, "\n"), "\n") f:close()
"""

CALL = r"""
local f = _G
for part in FN:gmatch("[^.]+") do f = f and f[part] end
local glyph = node.new("glyph")
local sets = {
  {}, {nil}, {0}, {-1}, {2^31}, {1e300}, {"x"}, {""}, {{}}, {true},
  {glyph}, {1, 1}, {nil, nil, nil}, {"x", "y", "z"}, {glyph, glyph},
  {glyph, -1}, {glyph, 2^31}, {glyph, "x"}, {0, -1}, {-1, -1}, {1, "x"}, {"x", -1}, {{}, {}},
}
for i, args in ipairs(sets) do
  io.stderr:write("ARGS " .. i .. "\n") io.stderr:flush()
  pcall(f, table.unpack(args, 1, 3))
end
io.stderr:write("DONE\n") io.stderr:flush()
"""
ARGS = ["", "nil", "0", "-1", "2^31", "1e300", '"x"', '""', "{}", "true", 'node.new("glyph")',
        "1, 1", "nil, nil, nil", '"x", "y", "z"', 'node.new("glyph"), node.new("glyph")',
        'node.new("glyph"), -1', 'node.new("glyph"), 2^31', 'node.new("glyph"), "x"', "0, -1", "-1, -1",
        '1, "x"', '"x", -1', "{}, {}"]
SKIP = ("tex.finish", "tex.runtoks", "tex.quittoks", "callback.register", "token.put_next")


def run(d, lua_file, fn=None):
    tex = os.path.join(d, "c.tex")
    pre = f'FN="{fn}" ' if fn else ""
    with open(tex, "w") as f:
        f.write("\\catcode`\\{=1 \\catcode`\\}=2\n\\directlua{" + pre + f'dofile("{lua_file}")' + "}\n\\end\n")
    env = {**os.environ, "RETEX_NO_SNAPSHOT": "1"}
    try:
        p = subprocess.run(CMD + ["-ini", "-interaction=batchmode", "c.tex"], cwd=d, capture_output=True,
                           timeout=20, env=env, stdin=subprocess.DEVNULL)
        return p.returncode, p.stderr.decode(errors="replace")
    except subprocess.TimeoutExpired as e:
        return "hang", (e.stderr or b"").decode(errors="replace")


with tempfile.TemporaryDirectory() as d:
    open(os.path.join(d, "list.lua"), "w").write(LIST)
    open(os.path.join(d, "call.lua"), "w").write(CALL)
    # node.direct too with API_SWEEP_DIRECT=1 (for retex: unchecked in
    # LuaTeX, it must still not crash retex).
    if os.environ.get("API_SWEEP_DIRECT"):
        open(os.path.join(d, "list.lua"), "w").write("DIRECT = true\n" + LIST)
    run(d, "list.lua")
    fns = [l for l in open(os.path.join(d, "functions.txt")).read().split() if not l.startswith(SKIP)]
    found = []
    for fn in fns:
        code, err = run(d, "call.lua", fn)
        marks = [l for l in err.splitlines() if l.startswith(("ARGS", "DONE"))]
        last = marks[-1] if marks else ""
        internal = "internal error" in err
        # Exit 1 is a TeX error (LuaTeX's node library reports bad
        # arguments so): not a finding.
        if internal or code in ("hang",) or (isinstance(code, int) and code not in (0, 1)) \
                or (last != "DONE" and code != 1):
            args = ARGS[int(last.split()[1]) - 1] if last.startswith("ARGS") else "?"
            found.append(f"{fn}({args}): {code}{' internal error' if internal else ''}")
            print(found[-1], flush=True)
    open(OUT, "w").write("\n".join(found) + "\n")
    print(f"{len(fns)} functions, {len(found)} findings in {OUT}")
