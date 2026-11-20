-- As-you-type completion for the retex language server (`retex lsp`).
--
-- * Opens after `\`, `{` and `,`, and follows the text as you type or
--   delete (backspace re-filters instead of closing the list).
-- * Inside braces (\cite{, \ref{, \begin{, ...) the matching is fuzzy:
--   `\cite{pinsoro` lists every key containing "pinsoro". The server
--   itself only returns keys that start with the typed text, so it is
--   asked once per argument with an empty prefix, and the filtering
--   happens here with matchfuzzy().
-- * Command names (`\tex...`) stay prefix-matched: the server caps that
--   list at 300 names, so it is asked again at each keystroke.
-- * Commands with arguments are inserted as snippets (`\textbf{|}`).
-- * Citations show as `key | Surname et al. | Start of the title…, Year`,
--   and the selected entry's full reference is in a float below the list.
--
-- Attached to a buffer by lua/retex/init.lua when the server starts there.

local M = {}

local kinds = vim.lsp.protocol.CompletionItemKind

local state = {
	key = nil, -- the context the cached items belong to
	items = nil, -- complete-items for that context
	snippets = {}, -- word -> snippet text, for the current items
	refs = {}, -- word -> full reference (fields, or plain text), for the info float
	seq = 0, -- the latest request; older answers are dropped
	done_at = nil, -- cursor after an accepted item: do not reopen there
}

-- The completion context before the cursor, or nil.
-- `start` is the 1-based byte column where the replaced text begins.
local function context(before)
	local open = before:match(".*(){")
	if open and not before:find("}", open, true) then
		local arg = before:sub(open + 1)
		local comma = arg:match(".*(),")
		local start = open + (comma or 0) + 1
		start = start + #before:sub(start):match("^%s*")
		return { kind = "arg", start = start, partial = before:sub(start) }
	end
	local s = before:match("\\()%a*$")
	if s then
		return { kind = "cmd", start = s, partial = before:sub(s) }
	end
end

local function key_of(buf, row, ctx)
	return table.concat({ buf, row, ctx.kind, ctx.start, ctx.kind == "cmd" and ctx.partial or "" }, ":")
end

-- Plain text from a .bib field: no braces, no accent commands (M\"osenlechner).
local function plain(s)
	return vim.trim((s:gsub("\\%a+%s*", ""):gsub("\\.", ""):gsub("[{}]", ""):gsub("%s+", " ")))
end

local function shorten(s, n)
	return vim.fn.strchars(s) > n and vim.trim(vim.fn.strcharpart(s, 0, n)) .. "…" or s
end

-- A citation's detail, as the server sends it ("Authors, Year, Title"),
-- split into its fields; nil for other details.
local function parse_cite(detail)
	local authors, year, title = detail:match("^(.-), (%d%d%d%d%a?), (.*)$")
	if not authors then
		return nil
	end
	return { authors = vim.tbl_map(plain, vim.split(authors, "%s+and%s+")), year = year, title = plain(title) }
end

-- "Surname et al." for the list.
local function first_author(ref)
	local first = ref.authors[1]
	-- "Lemaignan, S." -> Lemaignan; "Donald Knuth" -> Knuth
	first = first:match("^([^,]+),") or first:match("(%S+)$") or first
	return #ref.authors > 1 and first .. " et al." or first
end

local function to_vim(item)
	local new = (item.textEdit and item.textEdit.newText) or item.insertText or item.label
	local word = new
	if item.insertTextFormat == 2 then
		word = item.filterText or (item.label:gsub("^\\", ""))
		state.snippets[word] = new
	end
	local detail = item.detail or ""
	local ref = parse_cite(detail)
	if ref then
		-- A citation, as: key | Surname et al. | Start of the title…, Year
		-- Only the "kind" column takes a colour per item, so it holds the
		-- authors; the menu column has the theme's PmenuExtra.
		state.refs[word] = ref
		return {
			word = word, abbr = item.label, dup = 1, empty = 1,
			kind = first_author(ref), kind_hlgroup = "RetexCiteAuthorsDim",
			menu = ("%s, %s"):format(shorten(ref.title, require("retex").config.title_length), ref.year),
		}
	end
	local menu = shorten(detail, 60)
	if menu ~= detail then
		state.refs[word] = { text = detail }
	end
	return { word = word, abbr = item.label, kind = kinds[item.kind] or "", menu = menu, dup = 1, empty = 1 }
end

-- Colours. The full reference (in the float) uses the theme's Identifier,
-- Number and String; the list uses the authors' colour dimmed towards the
-- menu's background. Override any of these groups to taste.
local function blend(fg, bg, a)
	local function ch(c, s)
		return bit.band(bit.rshift(c, s), 0xff)
	end
	local function mix(s)
		return math.floor(ch(fg, s) * a + ch(bg, s) * (1 - a) + 0.5)
	end
	return mix(16) * 0x10000 + mix(8) * 0x100 + mix(0)
end

local function set_colours()
	vim.api.nvim_set_hl(0, "RetexCiteAuthors", { link = "Identifier", default = true })
	vim.api.nvim_set_hl(0, "RetexCiteYear", { link = "Number", default = true })
	vim.api.nvim_set_hl(0, "RetexCiteTitle", { link = "String", default = true })
	local fg = vim.api.nvim_get_hl(0, { name = "Identifier", link = false }).fg
	local bg = vim.api.nvim_get_hl(0, { name = "Pmenu", link = false }).bg
		or vim.api.nvim_get_hl(0, { name = "Normal", link = false }).bg
	if fg and bg then
		vim.api.nvim_set_hl(0, "RetexCiteAuthorsDim", { fg = blend(fg, bg, 0.6), default = true })
	else
		vim.api.nvim_set_hl(0, "RetexCiteAuthorsDim", { link = "Comment", default = true })
	end
end
set_colours()
vim.api.nvim_create_autocmd("ColorScheme", {
	callback = function()
		vim.api.nvim_set_hl(0, "RetexCiteAuthorsDim", {}) -- recompute from the new theme
		set_colours()
	end,
})

local info = { buf = nil, win = nil }
local ns = vim.api.nvim_create_namespace("retex.completion.info")

local function close_info()
	if info.win and vim.api.nvim_win_is_valid(info.win) then
		vim.api.nvim_win_close(info.win, true)
	end
	info.win = nil
end

-- `ev`: a copy of v:event from CompleteChanged (the list's place and size).
local function show_info(ev)
	local item = ev.completed_item
	local ref = item and item.word and state.refs[item.word]
	if not ref or not ev.row or not vim.fn.mode():match("^i") then
		return close_info()
	end
	local text, marks = "", {}
	local function add(s, hl)
		if hl then
			marks[#marks + 1] = { #text, #text + #s, hl }
		end
		text = text .. s
	end
	if ref.text then
		add(ref.text)
	else
		add(table.concat(ref.authors, "; "), "RetexCiteAuthors")
		add(" (")
		add(ref.year, "RetexCiteYear")
		add("). ")
		add(ref.title, "RetexCiteTitle")
	end
	if not (info.buf and vim.api.nvim_buf_is_valid(info.buf)) then
		info.buf = vim.api.nvim_create_buf(false, true)
	end
	vim.api.nvim_buf_set_lines(info.buf, 0, -1, false, { text })
	vim.api.nvim_buf_clear_namespace(info.buf, ns, 0, -1)
	for _, m in ipairs(marks) do
		vim.api.nvim_buf_set_extmark(info.buf, ns, 0, m[1], { end_col = m[2], hl_group = m[3] })
	end

	local width = math.min(math.max(ev.width + (ev.scrollbar and 1 or 0), 60), vim.o.columns - 2)
	local cfg = {
		relative = "editor", row = ev.row + ev.height, col = math.max(0, math.min(ev.col, vim.o.columns - width - 2)),
		width = width, height = 1, style = "minimal", border = "rounded", focusable = false, zindex = 250,
	}
	if info.win and vim.api.nvim_win_is_valid(info.win) then
		vim.api.nvim_win_set_config(info.win, cfg)
	else
		info.win = vim.api.nvim_open_win(info.buf, false, cfg)
		vim.wo[info.win].wrap = true
		vim.wo[info.win].linebreak = true
	end
	cfg.height = vim.api.nvim_win_text_height(info.win, {}).all
	if cfg.row + cfg.height + 2 > vim.o.lines - vim.o.cmdheight then
		cfg.row = math.max(0, ev.row - cfg.height - 2)
	end
	vim.api.nvim_win_set_config(info.win, cfg)
end

local function show(ctx)
	if not vim.fn.mode():match("^i") or not state.items then
		return
	end
	local list = state.items
	if ctx.kind == "arg" and ctx.partial ~= "" then
		list = vim.fn.matchfuzzy(list, ctx.partial, { key = "word" })
	end
	if #list > 0 then
		vim.fn.complete(ctx.start, list)
	end
end

local function current(buf)
	local row, col = unpack(vim.api.nvim_win_get_cursor(0))
	local line = vim.api.nvim_get_current_line()
	local ctx = context(line:sub(1, col))
	return ctx, row, col, line, ctx and key_of(buf, row, ctx)
end

function M.trigger(buf, force)
	local client = vim.lsp.get_clients({ bufnr = buf, name = "retex" })[1]
	if not client then
		return
	end
	local ctx, row, col, line, key = current(buf)
	if not ctx then
		state.key = nil
		return
	end
	if not force and key == state.key and state.items then
		return show(ctx)
	end
	state.key, state.items, state.snippets, state.refs = key, nil, {}, {}
	state.seq = state.seq + 1
	local seq = state.seq
	-- Inside braces, ask at the start of the argument: every candidate.
	local at = ctx.kind == "arg" and ctx.start - 1 or col
	local params = {
		textDocument = { uri = vim.uri_from_bufnr(buf) },
		position = { line = row - 1, character = vim.str_utfindex(line, client.offset_encoding, at, false) },
	}
	client:request("textDocument/completion", params, function(err, result)
		if err or seq ~= state.seq then
			return
		end
		local items = result and (result.items or result) or {}
		state.items = vim.tbl_map(to_vim, items)
		vim.schedule(function()
			-- The cursor may have moved while the server answered.
			local now, _, _, _, now_key = current(buf)
			if now and now_key == state.key then
				show(now)
			end
		end)
	end, buf)
end

function M.attach(_, buf)
	vim.bo[buf].completeopt = "menu,menuone,noselect,fuzzy"
	local group = vim.api.nvim_create_augroup("retex.completion." .. buf, { clear = true })

	vim.api.nvim_create_autocmd({ "TextChangedI", "TextChangedP" }, {
		group = group,
		buffer = buf,
		callback = function(ev)
			-- Moving through the list with <C-n>/<C-p> inserts the item: leave it.
			if ev.event == "TextChangedP" and vim.fn.complete_info({ "selected" }).selected ~= -1 then
				return
			end
			local pos = vim.api.nvim_win_get_cursor(0)
			if state.done_at and state.done_at[1] == pos[1] and state.done_at[2] == pos[2] then
				return
			end
			state.done_at = nil
			M.trigger(buf)
		end,
	})

	-- The info float follows the selection (windows cannot open under the
	-- completion's text lock, hence the schedule).
	vim.api.nvim_create_autocmd("CompleteChanged", {
		group = group,
		buffer = buf,
		callback = function()
			local ev = vim.deepcopy(vim.v.event)
			vim.schedule(function()
				if vim.fn.pumvisible() == 1 then
					show_info(ev)
				else
					close_info()
				end
			end)
		end,
	})

	vim.api.nvim_create_autocmd("CompleteDone", {
		group = group,
		buffer = buf,
		callback = function()
			vim.schedule(close_info)
			local item = vim.v.completed_item
			if vim.v.event.reason ~= "accept" or not item or not item.word then
				return
			end
			state.done_at = vim.api.nvim_win_get_cursor(0)
			local snippet = state.snippets[item.word]
			if not snippet then
				return
			end
			vim.schedule(function()
				local row, col = unpack(vim.api.nvim_win_get_cursor(0))
				vim.api.nvim_buf_set_text(buf, row - 1, col - #item.word, row - 1, col, {})
				state.done_at = nil
				vim.snippet.expand(snippet)
			end)
		end,
	})

	vim.api.nvim_create_autocmd("InsertLeave", {
		group = group,
		buffer = buf,
		callback = function()
			state.key, state.items, state.done_at = nil, nil, nil
			close_info()
		end,
	})

	local key = require("retex").config.trigger
	if key then
		vim.keymap.set("i", key, function()
			M.trigger(buf, true)
		end, { buffer = buf, desc = "retex completion" })
	end
end

return M
