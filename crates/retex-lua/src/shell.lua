-- os.execute and io.popen under LuaTeX's shell escape modes.
--
-- Behaviour observed with luatex: status.shell_escape is 0 (disabled),
-- 1 (enabled) or 2 (restricted to the commands in shell_escape_commands);
-- os.execute() returns that mode; os.execute(cmd) returns the raw wait
-- status (exit code * 256) or nil plus a message; io.popen refuses with
-- its own messages.
--
-- On Windows, os.execute and io.popen run the command line with cmd.exe
-- (`cmd /c`), and what retex puts before it is in cmd.exe's syntax.
local output_directory, private_output_directory, command_hook, windows = ...
local execute, popen = os.execute, io.popen
local find, gsub, sub = string.find, string.gsub, string.sub

local function mode()
  return status.shell_escape
end

-- retex's in-process mode (the embedding interface's default): documents
-- see the restricted mode (status.shell_escape is 2), but only the
-- commands retex answers itself run (latexminted, makeindex, minted 2's
-- pygmentize); no program is started.
local function in_process_only()
  return status.retex_shell_in_process == true
end
local NO_PROGRAM = "Command execution disabled: retex runs only the commands it answers itself"

-- The words of a command line, honouring single and double quotes.
local function words(cmd)
  local out, cur, i, n, inword = {}, {}, 1, #cmd, false
  while i <= n do
    local c = sub(cmd, i, i)
    if c == "'" or c == '"' then
      local j = find(cmd, c, i + 1, true) or (n + 1)
      cur[#cur + 1] = sub(cmd, i + 1, j - 1)
      inword, i = true, j + 1
    elseif find(c, "^%s$") then
      if inword then out[#out + 1] = table.concat(cur); cur, inword = {}, false end
      i = i + 1
    else
      cur[#cur + 1] = c
      inword, i = true, i + 1
    end
  end
  if inword then out[#out + 1] = table.concat(cur) end
  return out
end

local function allowed(name)
  local list = kpse.var_value("shell_escape_commands") or ""
  for c in list:gmatch("[^,%s]+") do
    if c == name then return true end
  end
  return false
end

-- In restricted mode the command must be an allowed program, and every
-- word is passed quoted, so shell metacharacters cannot start another
-- command. A single quote anywhere is a quoting error (observed; double
-- quotes are fine): the second result is then "quote".
local function restricted(cmd)
  if find(cmd, "'", 1, true) then return nil, "quote" end
  local w = words(cmd)
  if #w == 0 or not allowed(w[1]) then return nil end
  if windows then
    -- Double quotes for cmd.exe (TeX Live's documentation of restricted
    -- mode: on Unix they become single quotes). The program, an allowed
    -- name, is not quoted: a line that starts with a double quote loses
    -- it and its last one to cmd /c.
    for i = 2, #w do w[i] = '"' .. w[i] .. '"' end
    return table.concat(w, " ")
  end
  for i = 1, #w do w[i] = "'" .. gsub(w[i], "'", "'\\''") .. "'" end
  return table.concat(w, " ")
end

-- With an output directory, commands get it in TEXMF_OUTPUT_DIRECTORY, as
-- TeX Live's engines set it for the programs they run (minted, for one,
-- looks for its files there).
-- os.setenv: the variables set are kept here (false for unset), seen by
-- os.getenv and exported to the commands run; the process environment
-- itself is not changed. Like LuaTeX's, it returns nil.
local env_set, getenv = {}, os.getenv

function os.setenv(key, value)
  env_set[key] = value ~= nil and tostring(value) or false
  return nil
end

function os.getenv(key)
  local v = env_set[key]
  if v ~= nil then return v or nil end
  -- LuaTeX sets TEXMF_OUTPUT_DIRECTORY from -output-directory.
  if key == "TEXMF_OUTPUT_DIRECTORY" then
    local dir = output_directory()
    if dir then return dir end
  end
  return getenv(key)
end

-- Programs that work on the job's auxiliary files.
local aux_tools = {
  makeindex = true, mendex = true, upmendex = true, xindy = true, texindy = true,
  bibtex = true, bibtex8 = true, bibtexu = true, biber = true,
}
local eps_tools = { epstopdf = true, repstopdf = true, rpstopdf = true }

local function quote(s)
  return "'" .. gsub(s, "'", "'\\''") .. "'"
end

local function exists(p) local f = io.open(p, "rb") if f then f:close() return true end end

-- cmd.exe: a word quoted as Windows programs split their command lines
-- (backslashes before a double quote doubled), only when it has to be.
local function wquote(s)
  if s ~= "" and not find(s, '[%s"&|<>()^%%!,;=]') then return s end
  s = gsub(s, '(\\*)"', function(b) return b .. b .. '\\"' end)
  s = gsub(s, "(\\+)$", "%1%1")
  return '"' .. s .. '"'
end

-- What cmd /c does to a command line that starts with a double quote
-- (`cmd /?`): it loses that quote and the last one, unless the line has
-- exactly two, with white space and none of &<>()@^| between them,
-- around the name of a program. A command after retex's own `set` no
-- longer starts the line: this keeps its meaning.
local function cmd_line(cmd)
  if sub(cmd, 1, 1) ~= '"' then return cmd end
  local _, n = gsub(cmd, '"', "")
  local close = find(cmd, '"', 2, true)
  if n == 2 then
    local name = sub(cmd, 2, close - 1)
    if find(name, "%s") and not find(name, "[&<>()@^|]")
      and (exists(name) or exists(name .. ".exe")) then
      return cmd
    end
  end
  local last = #cmd - (find(string.reverse(cmd), '"', 1, true) or 1) + 1
  return sub(cmd, 2, last - 1) .. sub(cmd, last + 1)
end

-- The cmd.exe counterpart of with_output_directory: `set "K=v" & ` and
-- `cd /d "dir" && ` before the command line. `generated`: a line made
-- here (os.spawn), not the document's. A variable set so is not seen as
-- %K% in the same line (cmd.exe expands those first).
local function cmd_prefixed(cmd, generated)
  local prefix = {}
  for k, v in pairs(env_set) do
    if find(k, "^[%a_][%w_]*$") then prefix[#prefix + 1] = 'set "' .. k .. "=" .. (v or "") .. '" & ' end
  end
  table.sort(prefix)
  local dir = output_directory()
  if dir and env_set.TEXMF_OUTPUT_DIRECTORY == nil then
    prefix[#prefix + 1] = 'set "TEXMF_OUTPUT_DIRECTORY=' .. dir .. '" & '
  end
  local args = words(cmd)
  local w = args[1]
  if w then w = gsub(gsub(w, "^.*[/\\]", ""), "%.[eE][xX][eE]$", "") end
  local cd
  if dir and private_output_directory() and w and aux_tools[w] then
    local cwd = (lfs and lfs.currentdir and lfs.currentdir()) or "."
    for _, v in ipairs({ "INDEXSTYLE", "BIBINPUTS", "BSTINPUTS" }) do
      prefix[#prefix + 1] = 'set "' .. v .. "=" .. cwd .. ";" .. (os.getenv(v) or "") .. '" & '
    end
    cd = true
  elseif dir and private_output_directory() and w and eps_tools[w] then
    local figure
    for i = 2, #args do
      if sub(args[i], 1, 1) ~= "-" then figure = args[i] break end
    end
    cd = figure and not exists(figure) and exists(dir .. "/" .. figure)
  end
  if cd then prefix[#prefix + 1] = 'cd /d "' .. gsub(dir, "/", "\\") .. '" && ' end
  if #prefix == 0 then
    -- cmd /c's quote rule applies to the line itself: a line made here
    -- keeps its quotes in a further pair.
    if generated and sub(cmd, 1, 1) == '"' then return '"' .. cmd .. '"' end
    return cmd
  end
  return table.concat(prefix) .. (generated and cmd or cmd_line(cmd))
end

local function with_output_directory(cmd, generated)
  if windows then return cmd_prefixed(cmd, generated) end
  -- `unset K;` and `export K=v;` before the command.
  local unset, prefix = {}, {}
  for k, v in pairs(env_set) do
    if find(k, "^[%a_][%w_]*$") then
      if v then
        -- Exported, so that the command line itself can use it ($K).
        prefix[#prefix + 1] = "export " .. k .. "=" .. quote(v) .. "; "
      else
        unset[#unset + 1] = "unset " .. k .. "; "
      end
    end
  end
  table.sort(unset)
  table.sort(prefix)
  prefix = { table.concat(unset), table.concat(prefix) }
  -- Exported too, so that `$TEXMF_OUTPUT_DIRECTORY` in the command line
  -- has the value.
  local dir = output_directory()
  if dir and env_set.TEXMF_OUTPUT_DIRECTORY == nil then
    prefix[#prefix + 1] = "export TEXMF_OUTPUT_DIRECTORY=" .. quote(dir) .. "; "
  end
  -- With retex's own directory for auxiliary files, index and
  -- bibliography tools run there, where the files they read are (imakeidx
  -- runs `makeindex <job>.idx`); the document's directory stays in their
  -- search paths, for its styles and databases.
  local w = words(cmd)[1]
  if dir and private_output_directory() and w and aux_tools[w] then
    local cwd = getenv("PWD") or "."
    for _, v in ipairs({ "INDEXSTYLE", "BIBINPUTS", "BSTINPUTS" }) do
      prefix[#prefix + 1] = "export " .. v .. "=" .. quote(cwd .. ":") .. '"$' .. v .. '"; '
    end
    prefix[#prefix + 1] = "cd " .. quote(dir) .. " && "
  elseif dir and private_output_directory() and w and eps_tools[w] then
    -- epstopdf converts a figure the document wrote there itself
    -- (grfguide's filecontents* a.eps) where the figure is; the
    -- conversion is found there too.
    local args = words(cmd)
    local figure
    for i = 2, #args do
      if sub(args[i], 1, 1) ~= "-" then figure = args[i] break end
    end
    if figure and not exists(figure) and exists(dir .. "/" .. figure) then
      prefix[#prefix + 1] = "cd " .. quote(dir) .. " && "
    end
  end
  return table.concat(prefix) .. cmd
end

local function wait_status(ok, how, code)
  if how == "exit" then return code * 256 end
  if how == "signal" then return code end
  return ok and 0 or 256
end

-- Whether the mode allows command line `cmd`.
local function permitted(cmd)
  local m = mode()
  if m == 1 then return true end
  return m == 2 and restricted(cmd) ~= nil
end

-- Commands retex runs in process (its makeindex, latexminted, minted 2's
-- pygmentize): in the directory the program would run in. Returns the
-- status and the terminal output, or nil; with `dry`, only whether it
-- would. The hook answers only permitted commands, except minted 2's.
local function in_process(cmd, dry)
  local w = words(cmd)[1]
  local dir = output_directory()
  -- latexminted works in TEXMF_OUTPUT_DIRECTORY, where minted writes its
  -- files; the other programs in retex's own directory for auxiliary
  -- files, where the job's files are, and else in the current one.
  if w == "latexminted" then dir = dir or "." end
  if not (dir and (w == "latexminted" or private_output_directory())) then dir = "." end
  return command_hook(cmd, dir, dry or false, permitted(cmd))
end

-- Where the terminal output of a command run in process goes (retex's
-- default mode sends it to the log).
function os.retex_tool_output(out)
  io.stderr:write(out)
end

function os.execute(cmd)
  local m = mode()
  if cmd == nil then return m end
  local status, out = in_process(cmd)
  if status then
    os.retex_tool_output(out)
    return status * 256
  end
  if m == 0 then return nil, "All command execution disabled." end
  if m == 2 then
    if in_process_only() then return nil, NO_PROGRAM end
    local why
    cmd, why = restricted(cmd)
    if why then return nil, "Quoting error in system command line." end
    if not cmd then return nil, "Command execution disabled via shell_escape='p'" end
  end
  return wait_status(execute(with_output_directory(cmd)))
end

-- pdfTeX's \write18 (retex's pdfTeX identity): runs `cmd` as
-- os.execute does, and says what happened for pdfTeX's `runsystem` log
-- line: "executed", "allowed" (restricted mode, an allowed program),
-- "restricted" (not allowed, or badly quoted) or "disabled".
function os.retex_runsystem(cmd)
  local m = mode()
  if m == 0 then return "disabled" end
  if m == 2 then
    local q, why = restricted(cmd)
    if why or not q then return "restricted" end
    if in_process_only() and not in_process(cmd, true) then return "restricted" end
  end
  os.execute(cmd)
  return m == 1 and "executed" or "allowed"
end

-- os.spawn(cmd): runs a program without a shell, from a table of
-- arguments or a command line split into words (quotes honoured, no
-- quoting error), and returns its exit code, or nil and a message
-- (observed with lualatex; gregoriotex runs gregorio so). In restricted
-- mode the program must be one of shell_escape_commands.
function os.spawn(cmd)
  local m = mode()
  if m == 0 then return nil, "All command execution disabled." end
  local argv = {}
  if type(cmd) == "table" then
    for i, a in ipairs(cmd) do argv[i] = tostring(a) end
  else
    argv = words(tostring(cmd))
  end
  if #argv == 0 then return nil, "Empty command" end
  if m == 2 and not allowed(argv[1]) then
    return nil, "Command execution disabled via shell_escape='p'"
  end
  local line = {}
  for i, a in ipairs(argv) do line[i] = windows and wquote(a) or quote(a) end
  local status, out = in_process(table.concat(argv, " "))
  if status then
    os.retex_tool_output(out)
    return status
  end
  if in_process_only() then return nil, NO_PROGRAM end
  local ok, how, code = execute(with_output_directory(table.concat(line, " "), true))
  if how == "exit" then return code end
  if how == "signal" then return nil, "signal " .. tostring(code) end
  return ok and 0 or 1
end

-- `merge_stderr`: also read what the command writes to its standard
-- error (retex's default mode keeps both out of the terminal).
local function do_popen(cmd, how, merge_stderr)
  -- A command run in process is not read from a pipe: os.execute runs it
  -- (retex's default mode falls back to it).
  if merge_stderr and in_process(cmd, true) then return nil end
  local m = mode()
  if m == 0 then return nil, "all command execution is disabled" end
  if m == 2 then
    if in_process_only() then return nil, "specific command execution disabled" end
    local why
    cmd, why = restricted(cmd)
    if why then return nil, "bad command line quoting" end
    if not cmd then return nil, "specific command execution disabled" end
  end
  local merge = merge_stderr
  if merge and windows then
    -- cmd.exe has no command group that takes any command line: only a
    -- simple command's standard error is merged.
    merge = not find(cmd, "[&|<>]")
  end
  cmd = with_output_directory(cmd)
  if merge then cmd = windows and cmd .. " 2>&1" or "{ " .. cmd .. "\n} 2>&1" end
  return popen(cmd, how)
end

function io.popen(cmd, how)
  return do_popen(cmd, how)
end

-- For retex's default mode: the command's output, standard error
-- included, from a pipe.
function os.retex_popen_all(cmd)
  return do_popen(cmd, "r", true)
end
