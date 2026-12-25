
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
  local ROW, CELL
  for k, v in pairs(node.subtypes("hlist")) do
    if v == "alignment" then
      ROW = k
    elseif v == "cell" then
      CELL = k
    end
  end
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

  -- The style of an OpenType text font (`\\mathbf` with fontspec): B, I, X
  -- (bold italic) or nothing. The letters of a math font have their own.
  local styles = {}
  local function text_style(f)
    if not styles[f] then
      local t = font.getfont(f) or {}
      local n = (t.psname or t.fullname or t.name or ""):lower()
      local bold = n:find("bold", 1, true)
      local italic = n:find("italic", 1, true) or n:find("oblique", 1, true)
      styles[f] = (t.MathConstants or not (bold or italic)) and ""
        or bold and (italic and "X" or "B") or "I"
    end
    return styles[f]
  end

  local function family(fam, style)
    return node.family_font(fam, math.max(style - 1, 0))
  end

  local function char(f, c)
    local n = name(f)
    if n then
      return "c" .. n .. ":" .. c
    elseif c < 0xE000 or (c > 0xF8FF and c < 0xF0000) then
      return "u" .. text_style(f) .. c
    end
    -- A glyph without a character of its own: its text.
    local t = font.getfont(f)
    t = t and t.characters and t.characters[c]
    t = t and t.tounicode
    if type(t) ~= "string" or #t ~= 4 then
      return UNKNOWN
    end
    return "u" .. text_style(f) .. tonumber(t, 16)
  end

  local list, box, content

  -- A period in a box, raised or not (`\ddots`), with its height.
  local function field_box(n)
    local s = box(n)
    if n and n.shift ~= 0 and (s:find("^b{u46}$") or s:find("^b{c[%w_%-]+:%d+}$")) then
      s = s .. "h" .. math.floor(-n.shift / tex.sp("1em") * 1000 + 0.5)
    end
    return s
  end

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
      return "{" .. field_box(n.list) .. "}"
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
  function content(head)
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

  -- Whether glue `n` fills the cell of an alignment.
  local function fills(n)
    return n.id == SKIP and n.stretch > 0 and n.stretch_order > 0
  end

  -- A cell of an alignment: its side and its content.
  local function cell(c)
    local first, last, started = false, false, false
    for n in node.traverse(c.head) do
      if fills(n) then
        if started then
          last = true
        else
          first = true
        end
      elseif n.id == GLYPH or n.id == WHAT or ((n.id == HBOX or n.id == VBOX) and box(n) ~= "") then
        started, last = true, false
      end
    end
    local side = first and (last and "c" or "r") or "l"
    return "k" .. (started and side or "c") .. "{" .. content(c.head) .. "}"
  end

  -- The rows and cells of alignment `n`, a vertical list: nothing known if
  -- there are rules between the rows, or a cell spans columns (it is wider
  -- than the others of its column).
  local function rows(n)
    local out, widths = {}, {}
    local over = false
    for r in node.traverse(n.head) do
      -- (The \lineskip or \baselineskip between the rows of \ooalign.)
      over = over or r.id == SKIP and (r.subtype == 1 or r.subtype == 2) and r.width < 0
      if r.id == LINE then
        if visible(r) then
          return UNKNOWN
        end
      elseif r.id == HBOX and r.subtype == ROW then
        local cells = {}
        for c in node.traverse(r.head) do
          if c.id == HBOX and c.subtype == CELL then
            local k = #cells + 1
            if math.abs((widths[k] or c.width) - c.width) > 10 then
              return UNKNOWN
            end
            widths[k] = c.width
            cells[k] = cell(c)
          end
        end
        out[#out + 1] = "o{" .. table.concat(cells) .. "}"
      elseif (r.id == HBOX or r.id == VBOX) and box(r) ~= "" then
        return UNKNOWN
      end
    end
    return (over and "y{" or "t{") .. table.concat(out) .. "}"
  end

  -- Box `n`: nothing if it shows nothing. A vertical list is only known
  -- if it is one box (a \vcenter, a \raisebox), an alignment, or three
  -- periods (`\vdots`).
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
    local dots = 0
    for m in node.traverse(n.head) do
      if m.id == HBOX and m.subtype == ROW then
        return rows(n)
      elseif m.id == HBOX and m.head and m.head.id == GLYPH and m.head.char == 46
          and not m.head.next then
        dots = dots + 1
      elseif m.id ~= SKIP and m.id ~= SHIFT then
        dots = dots + 4
      end
    end
    if dots == 3 then
      return "b{u8942}"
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
