-- The retex plugin for Neovim (0.11 and later): starts `retex lsp` for TeX
-- and BibTeX files, with completion as you type in TeX files
-- (lua/retex/completion.lua).
--
--   require('retex').setup({
--     cmd = { 'retex', 'lsp' }, -- the server's command
--     lsp = true,               -- start the server for tex, plaintex and bib buffers
--     completion = true,        -- retex's completion as you type in tex and
--                               -- plaintex buffers (false: leave
--                               -- completion to another plugin, nvim-cmp or blink)
--     title_length = 30,        -- characters of a title in the completion list
--     trigger = '<C-Space>',    -- insert-mode key that opens the list (false: none)
--   })
--
-- setup() may be called again to change options. After it, other fields
-- of the server's configuration are changed with vim.lsp.config('retex', {...}).

local M = {}

local defaults = {
	cmd = { "retex", "lsp" },
	lsp = true,
	completion = true,
	title_length = 30,
	trigger = "<C-Space>",
}

M.config = vim.deepcopy(defaults)

function M.setup(opts)
	if vim.fn.has("nvim-0.11") == 0 then
		vim.notify("retex: the plugin needs Neovim 0.11 or later", vim.log.levels.WARN)
		return
	end
	M.config = vim.tbl_deep_extend("force", vim.deepcopy(defaults), opts or {})

	vim.lsp.config("retex", {
		cmd = M.config.cmd,
		filetypes = { "tex", "plaintex", "bib" },
		root_markers = { ".latexmkrc", ".git" },
	})

	local group = vim.api.nvim_create_augroup("retex", { clear = true })
	vim.api.nvim_create_autocmd("LspAttach", {
		group = group,
		callback = function(args)
			local client = vim.lsp.get_client_by_id(args.data.client_id)
			-- In .bib files the server gives hints and their fixes; the
			-- completion opened by `{` and `,` is for TeX sources.
			if
				client
				and client.name == "retex"
				and M.config.completion
				and vim.bo[args.buf].filetype ~= "bib"
			then
				require("retex.completion").attach(client, args.buf)
			end
		end,
	})

	vim.lsp.enable("retex", M.config.lsp)
end

return M
