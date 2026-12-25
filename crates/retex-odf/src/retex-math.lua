
-- retex-math.lua: the transcription of formulas, loaded with
-- retex-odf.lua. Each math list, after the expansion of macros and before
-- TeX makes boxes of it, is written into the mark of its formula as
-- /F (transcription), which `retex_flow::math` reads
-- (crates/retex-flow/src/math/transcript.rs has the notation; its writer
-- is here). A list with a part that has no transcription has no /F.

do
  local NOAD, FENCE, FRACTION = node.id("noad"), node.id("fence"), node.id("fraction")
  local RADICAL, ACCENT = node.id("radical"), node.id("accent")
  local STYLE, CHOICE = node.id("style"), node.id("choice")
  local CHAR, TEXT_CHAR = node.id("math_char"), node.id("math_text_char")
  local SUB_BOX, SUB_LIST = node.id("sub_box"), node.id("sub_mlist")
  local DELIM, GLYPH = node.id("delim"), node.id("glyph")
  local HBOX, VBOX, LINE = node.id("hlist"), node.id("vlist"), node.id("rule")
  local SKIP, SHIFT, WHAT = node.id("glue"), node.id("kern"), node.id("whatsit")
  local BREAK, PDF = node.id("disc"), node.subtype("pdf_literal")
  -- The skips and kerns in mu.
  local MU = 99
  -- LuaTeX's value of a thickness that is the font's.
  local DEFAULT = 1073741823
  local UNKNOWN = "?"

  -- The names of the TFM fonts by number, false for OpenType fonts.
  local names = {}
  local function name(f)
    if names[f] == nil then
      local t = font.getfont(f)
      local open = t and (t.format == "opentype" or t.format == "truetype")
      names[f] = not open and t and t.name and t.name:gsub("[^%w%-]", "_") or false
    end
    return names[f]
  end

  local function family(fam, style)
    return node.family_font(fam, math.max(style - 1, 0))
  end

  local function char(f, c)
    local n = name(f)
    if n then
      return "c" .. n .. ":" .. c
    elseif c < 0xE000 or (c > 0xF8FF and c < 0xF0000) then
      return "u" .. c
    end
    -- A glyph without a character of its own: its text.
    local t = font.getfont(f)
    t = t and t.characters and t.characters[c]
    t = t and t.tounicode
    if type(t) ~= "string" or #t ~= 4 then
      return UNKNOWN
    end
    return "u" .. tonumber(t, 16)
  end

  local list, box

  local function mu(w)
    return "s" .. math.floor(w / 65536 / 18 * 1000 + 0.5)
  end

  local function space(n, w)
    if n.subtype == MU then
      return mu(w)
    end
    return "s" .. math.floor(w / tex.sp("1em") * 1000 + 0.5)
  end

  -- A field of a noad (its nucleus, a script).
  local function field(n, style)
    if not n then
      return "{}"
    elseif n.id == CHAR or n.id == TEXT_CHAR then
      return "{" .. char(family(n.fam, style), n.char) .. "}"
    elseif n.id == SUB_LIST then
      return "{" .. list(n.list, style) .. "}"
    elseif n.id == SUB_BOX then
      return "{" .. box(n.list) .. "}"
    end
    return "{?}"
  end

  local function delimiter(n, style)
    if not n then
      return "{}"
    elseif n.small_char ~= 0 then
      return "{" .. char(family(n.small_fam, style), n.small_char) .. "}"
    elseif n.large_char ~= 0 or n.large_fam ~= 0 then
      return "{" .. char(family(n.large_fam, style), n.large_char) .. "}"
    end
    return "{}"
  end

  -- The styles are 0 (display), 1 (text), 2 (script), 3 (scriptscript).
  local function smaller(style)
    return math.min(math.max(style, 1) + 1, 3)
  end

  local function scripts(n, style)
    local s = smaller(style)
    return field(n.sub, s) .. field(n.sup, s)
  end

  function list(head, style)
    local out = {}
    for n in node.traverse(head) do
      local s
      local id = n.id
      if id == NOAD then
        local kind = n.subtype
        if kind == 1 then
          kind = style == 0 and 2 or 3
        end
        s = "n" .. kind .. field(n.nucleus, style) .. scripts(n, style)
      elseif id == STYLE then
        style = n.subtype // 2
      elseif id == CHOICE then
        s = list(({ [0] = n.display, n.text, n.script, n.scriptscript })[style], style)
      elseif id == FRACTION then
        local inner = style == 0 and 1 or smaller(style)
        s = (n.width == 0 and "f0" or "f1") .. field(n.num, inner) .. field(n.denom, inner)
          .. delimiter(n.left, style) .. delimiter(n.right, style)
      elseif id == RADICAL then
        s = "r" .. n.subtype .. field(n.nucleus, style) .. scripts(n, style)
          .. delimiter(n.left, style) .. field(n.degree, 3)
      elseif id == ACCENT then
        s = "a" .. field(n.nucleus, style) .. scripts(n, style) .. field(n.accent, style)
          .. field(n.bot_accent, style) .. "{" .. (n.overlay_accent and UNKNOWN or "") .. "}"
      elseif id == FENCE then
        s = "d" .. n.subtype .. delimiter(n.delim, style)
      elseif id == SKIP then
        s = space(n, n.width)
      elseif id == SHIFT then
        s = space(n, n.kern)
      elseif id == HBOX or id == VBOX or id == LINE then
        s = box(n)
      end
      out[#out + 1] = s
    end
    return table.concat(out)
  end

  local function visible(n)
    return n.width ~= 0 and (n.height < -DEFAULT or n.depth < -DEFAULT or n.height + n.depth > 0)
  end

  -- What a horizontal list holds.
  local function content(head)
    local out = {}
    local em = tex.sp("1em")
    -- The marks open: in a formula with a transcription, whose list is
    -- not looked at.
    local depth, formula = 0, nil
    for n in node.traverse(head) do
      local id = n.id
      local s
      if id == WHAT then
        local d = n.subtype == PDF and type(n.data) == "string" and n.data or ""
        if d:find("BDC$") then
          depth = depth + 1
          if not formula then
            local role = d:match("^/ODF <</R %((%a+)%)")
            local f = d:match("/F %(([^()]*)%)")
            if role == "math" or role == "mathc" or role == "mathd" then
              if not f then
                return UNKNOWN
              end
              formula = depth
              s = "m" .. f:sub(1, 1) .. "{" .. f:sub(2) .. "}"
            elseif role == "picture" or role == "table" or role == "uline" then
              return UNKNOWN
            end
          end
        elseif d == "EMC" then
          if formula == depth then
            formula = nil
          end
          depth = depth - 1
        end
      elseif formula then
        s = nil
      elseif id == GLYPH then
        s = char(n.font, n.char)
      elseif id == SKIP then
        s = n.width > em / 8 and "_" or nil
      elseif id == SHIFT then
        s = n.kern > em / 4 and "_" or nil
      elseif id == HBOX or id == VBOX or id == LINE then
        s = box(n)
      elseif id == BREAK and n.replace then
        s = content(n.replace)
      end
      out[#out + 1] = s
    end
    return table.concat(out)
  end

  -- Box `n`: nothing if it shows nothing. A vertical list is only known
  -- if it is one box (a \vcenter, a \raisebox).
  function box(n)
    if not n then
      return ""
    elseif n.id == LINE then
      return visible(n) and UNKNOWN or ""
    elseif not n.head then
      return ""
    elseif n.id == HBOX then
      local s = content(n.head)
      return s == "" and "" or "b{" .. s .. "}"
    end
    local s = ""
    for m in node.traverse(n.head) do
      if m.id == HBOX or m.id == VBOX or m.id == LINE then
        local t = box(m)
        if t ~= "" and s ~= "" then
          return UNKNOWN
        end
        s = s .. t
      end
    end
    return s
  end

  local STYLES = { display = 0, crampeddisplay = 0, text = 1, crampedtext = 1,
    script = 2, crampedscript = 2, scriptscript = 3, crampedscriptscript = 3 }

  luatexbase.add_to_callback("pre_mlist_to_hlist_filter", function(head, style)
    local at = STYLES[style] or 1
    local s = list(head, at)
    -- \displaystyle at the start (the cells of alignments).
    local n = head
    while n and (n.id == SKIP or n.id == SHIFT) do
      n = n.next
    end
    if n and n.id == STYLE then
      at = n.subtype // 2
    end
    retexodf.formula = not s:find(UNKNOWN, 1, true) and (at == 0 and "D" or "T") .. s or nil
    return true
  end, "retexodf.transcription")
end
