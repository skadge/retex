-- retex-odf.lua: loaded by retex before the document for
-- --output-format=odp and odt (see docs/design/odf.md). It marks the document's structure in the
-- PDF with marked content of tag /ODF, which the conversion to
-- OpenDocument reads:
--
--   paragraphs   /ODF <</R (p) /W hsize /A (j|l|r|c) /D listdepth
--                  /M totalleftmargin /I parindent /B baselineskip
--                  /E (environment)>> BDC
--                at the start of the first line's box and EMC at the end
--                of the last line's box, both at their positions (the
--                literals move the origin to the current point); the
--                ends of the other lines /ODF <</R (eol)>> DP, or
--                (hyphen) after a hyphenation, (join) where TeX has no
--                space (in a \url, after the hyphen of a compound word);
--   spaces       (text documents) /ODF <</R (space)>> DP at a space that
--                is narrow, (nbsp) at one where no line may break;
--   headings     /H level /N number in the mark of a heading's paragraph
--                (\@startsection's with a skip after; chapter heads, of
--                level 0 and one number for their paragraphs; titlesec's,
--                one number for the paragraphs of each);
--   LaTeX        R (doctitle), (author), (date) around \maketitle's parts;
--                (fn) around footnotes' texts, (fnmark) around their
--                marks, /K (key) in both for the notes that are not
--                LaTeX's footnotes, and (notemark) /K (key) >> DP where
--                one without a mark is; the rest of a text split between pages or columns
--                in marks of its own, with /Rest 1 (retexodf.balance);
--                /ODF <</R (float) /K (type)>> BDC around floats,
--                (caption) around captions, (capnum) around their
--                numbers; /ODF <</R (label) /K (key)>> DP at \label,
--                /ODF <</R (ref) /K (key)>> BDC around \ref, (pageref) around
--                \pageref; (pagerefs) around cleveref's \cpageref...,
--                whose links are the pages';
--   mathematics  R (math): inline, only characters (kept as text);
--                (mathc): inline, built (fractions, roots, stacked
--                scripts); (mathd): displayed; with /F (transcription)
--                (retex-math.lua);
--   tabulars     (mathc) with /Table 1, or (table) for those that hold
--                paragraphs; their rows /ODF <</R (row) /T t /B b>> BDC
--                and cells /ODF <</R (cell) /S span /L l /Rr r>> BDC;
--   beamer       R (title) around the frame title; (header), (footer),
--                (sidebar), (navigation), (background) around the
--                theme's parts; on title pages, (doctitle), (subtitle),
--                (author), (institute), (date) around their texts;
--   pictures     R (picture) around pgf (TikZ) pictures; with /Rule 1
--                around TeX's rules (text documents);
--   boxes        (text documents) R (box) around the picture of a
--                tcolorbox of text (its geometry and colours, see
--                retexodf.tcb), (boxtitle) around its title; R (code)
--                around the lines of fancyvrb's verbatim, /C 1 in the
--                marks of LaTeX's verbatim lines;
--   lists        R (label) around the labels of list items;
--   contents     /T (type) in the marks of the entries of tables of
--                contents and lists of figures (\contentsline's type);
--   pages        /ODF <</Frame n /Slide k /Part p>> DP: the number of
--                beamer's frame (counted by this code), the slide in it,
--                and the page of a frame with frame breaks;
--                /ODF <</TL x /TT y /TW w /TH h /Lang (name)>> DP:
--                LaTeX's text block, from the page box's corner, and the
--                language; /Nat n where a forced break ended the page,
--                the natural height of its material;
--   notes        /ODF <</R (note) /T <UTF-8 text>>> DP: the text of
--                beamer's notes of a slide.

retexodf = retexodf or {}

local bp = 72 / 72.27 / 65536
local math_abs = math.abs

local function num(v)
  return string.format("%.3f", (v or 0) * bp)
end

local function literal(data)
  local n = node.new("whatsit", "pdf_literal")
  n.mode = 0
  n.data = data
  return n
end

local function count(name)
  local ok, v = pcall(function() return tex.count[name] end)
  return ok and v or nil
end

local function dimen(name)
  local ok, v = pcall(function() return tex.dimen[name] end)
  return ok and v or 0
end

local HLIST = node.id("hlist")
local VLIST = node.id("vlist")
local RULE = node.id("rule")
local GLUE = node.id("glue")
local KERN = node.id("kern")
local PENALTY = node.id("penalty")
local DISC = node.id("disc")
local WHATSIT = node.id("whatsit")
local AUTOMATIC
for k, v in pairs(node.subtypes("disc")) do
  if v == "automatic" then
    AUTOMATIC = k
  end
end

-- The alignment of the paragraph being broken: from the stretch of
-- \leftskip and \rightskip.
local function alignment()
  local function stretches(g)
    return g and (g.stretch or 0) ~= 0
  end
  local l, r = stretches(tex.leftskip), stretches(tex.rightskip)
  if l and r then
    return "c"
  elseif r then
    return "l"
  elseif l then
    return "r"
  end
  return "j"
end

-- The characters of \url (in mathematics, but no formula): lines break
-- between them without a space.
local url = luatexbase.new_attribute("retexodf@url")

function retexodf.url()
  tex.setattribute(url, 1)
end

-- Where a line may break without a space (after the hyphen of a compound
-- word, at a \slash, an \allowbreak or an \hspace{0pt}): on the last glyph
-- or discretionary before it. Not where a break is forced: lines apart.
local tight = luatexbase.new_attribute("retexodf@tight")
local GLYPH = node.id("glyph")

luatexbase.add_to_callback("pre_linebreak_filter", function(head)
  local last, breaks
  for n in node.traverse(head) do
    local id = n.id
    if id == GLYPH or id == DISC then
      if last and (breaks or last.id == DISC) then
        node.set_attribute(last, tight, 1)
      end
      last, breaks = n, false
    elseif id == GLUE and n.width == 0 and n.stretch_order == 0 then
      breaks = true
    elseif id == PENALTY and n.penalty > -10000 then
      breaks = breaks or n.penalty < 10000
    elseif id ~= KERN and id ~= WHATSIT then
      last = nil
    end
  end
  return true
end, "retexodf.breaks")

luatexbase.add_to_callback("post_linebreak_filter", function(head)
  local first, last
  for n in node.traverse_id(HLIST, head) do
    first = first or n
    last = n
  end
  -- (A paragraph of microtype's \leftprotrusion, which measures a letter.)
  if not first or token.get_macro("retexodf@measure") then
    return true
  end
  local env = token.get_macro("@currenvir") or ""
  local heading = ""
  if retexodf.heading then
    heading = string.format(" /H %d /N %d", retexodf.heading, retexodf.headings)
  end
  -- A line of LaTeX's verbatim (a paragraph of its own): /C 1; of a
  -- listing: /C and the width of its characters.
  local code = token.get_macro("retexodf@code")
  code = code and " /C " .. (code == "" and "1" or num(dimen("lst@width"))) or ""
  -- An entry of a table of contents (or of a list of figures): /T
  -- (type), \contentsline's first argument.
  if retexodf.toc then
    code = code .. string.format(" /T (%s)", (retexodf.toc:gsub("[()\\]", "")))
    retexodf.toc = nil
  end
  -- A paragraph from right to left: /Dir.
  if first.dir == "TRT" or first.direction == 1 then
    code = code .. " /Dir (R)"
  end
  local props = string.format(
    "/ODF <</R (p) /W %s /A (%s) /D %d /M %s /I %s /B %s /E (%s)%s%s>> BDC",
    num(tex.hsize), alignment(), count("@listdepth") or 0,
    num(dimen("@totalleftmargin")), num(tex.parindent),
    num(tex.baselineskip and tex.baselineskip.width), env:gsub("[()\\]", ""), heading, code)
  local b = literal(props)
  if first.head then
    first.head = node.insert_before(first.head, first.head, b)
  else
    first.head = b
  end
  local e = literal("EMC")
  if last.head then
    node.insert_after(last.head, node.tail(last.head), e)
  else
    last.head = e
  end
  -- The ends of the lines but the last, (hyphen) where a line is broken
  -- at a hyphenation (not after a hyphen of the text), (join) in a \url or
  -- where TeX has no space.
  -- (The glue of a \url, which stretches, is no space.)
  for n in node.traverse_id(HLIST, head) do
    for g in node.traverse_id(GLUE, n.head) do
      local before, after = g.prev, g.next
      while before and before.id ~= node.id("glyph") and before.id ~= GLUE do
        before = before.prev
      end
      while after and after.id ~= node.id("glyph") and after.id ~= GLUE do
        after = after.next
      end
      if before and after and before.id ~= GLUE and node.has_attribute(before, url)
        and after.id ~= GLUE and node.has_attribute(after, url) then
        g.stretch, g.shrink = 0, 0
      end
    end
    local d = n ~= last and n.head and node.tail(n.head)
    while d and (d.id == GLUE or d.id == PENALTY or d.id == KERN or d.id == WHATSIT
      or d.id == node.id("margin_kern")) do
      d = d.prev
    end
    if d then
      local role = d.id == DISC and d.subtype ~= AUTOMATIC and "hyphen"
        or d.id == GLYPH and node.has_attribute(d, url) and "join"
        or node.has_attribute(d, tight) and "join" or "eol"
      node.insert_after(n.head, d, literal("/ODF <</R (" .. role .. ")>> DP"))
    end
  end
  if not retexodf.keep then
    retexodf.heading = nil
  end
  return true
end, "retexodf.paragraphs")

-- Whether a formula is built: rules (fractions, roots) or stacked boxes.
local function built(h)
  for n in node.traverse(h) do
    if n.id == RULE or n.id == VLIST then
      return true
    end
    if n.id == HLIST and n.head and built(n.head) then
      return true
    end
  end
  return false
end

local LITERAL = node.subtype("pdf_literal")

-- Whether a formula is only \underline's box: a vlist of a line of
-- glyphs over a thin rule as wide as it (\underline{text}, set in
-- mathematics).
local function underline(h)
  local v
  for n in node.traverse(h) do
    if n.id == VLIST and not v then
      v = n
    elseif n.id == GLYPH or n.id == HLIST or n.id == VLIST or n.id == RULE then
      return false
    end
  end
  if not v then
    return false
  end
  local line, rule
  for n in node.traverse(v.head) do
    if n.id == HLIST and not line and not rule then
      line = n
    elseif n.id == RULE and line and not rule then
      rule = n
    elseif n.id ~= KERN and n.id ~= GLUE then
      return false
    end
  end
  if not (line and rule and line.head) or rule.height + rule.depth > 2 * 65536 then
    return false
  end
  if rule.width > 0 and math.abs(rule.width - line.width) > 65536 then
    return false
  end
  for n in node.traverse(line.head) do
    if n.id == RULE or n.id == VLIST or (n.id == HLIST and n.head and built(n.head)) then
      return false
    end
  end
  return true
end

-- Whether a list holds paragraphs (beamer's columns are vertically
-- centred in mathematics: not a formula) or a title page's parts (in
-- tabulars, set in mathematics).
local function holds_text(h)
  for n in node.traverse(h) do
    if n.id == WHATSIT and n.subtype == LITERAL and n.data then
      local role = n.data:match("^/ODF <</R %((%a+)%)")
      if role == "p" or role == "doctitle" or role == "subtitle" or role == "author"
          or role == "institute" or role == "date" then
        return true
      end
    end
    if (n.id == HLIST or n.id == VLIST) and n.head and holds_text(n.head) then
      return true
    end
  end
  return false
end

local ALIGNMENT, CELL
for k, v in pairs(node.subtypes("hlist")) do
  if v == "alignment" then
    ALIGNMENT = k
  elseif v == "cell" then
    CELL = k
  end
end
local RUNNING = -1073741824

-- Marks a list around its content.
local function wrap(box, open)
  if box.head then
    box.head = node.insert_before(box.head, box.head, literal(open))
    node.insert_after(box.head, node.tail(box.head), literal("EMC"))
  else
    box.head = literal(open)
    node.insert_after(box.head, box.head, literal("EMC"))
  end
end

-- The vertical rules at a cell's start (`first`) or end: 0, 1, or 2 for
-- a double rule (`||`), among the rules, glue, kerns and empty boxes
-- there (a \multicolumn cell ends with one), up to the column's \hfil
-- (an empty cell's rules on the other side are not counted).
local function vrules(cell, first)
  local n = first and cell.head or node.tail(cell.head)
  local count = 0
  for _ = 1, 10 do
    if not n or count == 2 then
      break
    end
    if n.id == RULE and n.height == RUNNING and n.width > 0 then
      count = count + 1
    elseif n.id == GLUE and n.stretch ~= 0 and (n.stretch_order or 0) > 0 then
      break
    elseif not (n.id == GLUE or n.id == KERN or n.id == RULE
        or ((n.id == HLIST or n.id == VLIST) and not n.head)) then
      break
    end
    n = first and n.next or n.prev
  end
  return count
end

-- Whether a cell holds a rule drawn across it (\cline's leaders), and
-- whether it holds nothing else.
local function rule_cell(c)
  local rule, other = false, false
  for m in node.traverse(c.head) do
    if m.id == GLUE and m.leader and m.leader.id == RULE and m.leader.height ~= RUNNING then
      rule = true
    elseif not (m.id == GLUE or m.id == KERN) then
      other = true
    end
  end
  return rule, not other
end

-- The space between a cell's edge (`first`: its left one) and its
-- content: \tabcolsep, 0 after @{}. A vertical rule there is the cell's
-- border, outside it; colortbl's background (leaders between kerns that
-- cancel them) takes no space.
local function padding(cell, first)
  local n = first and cell.head or node.tail(cell.head)
  local pad = 0
  for _ = 1, 20 do
    if not n then
      break
    end
    if n.id == RULE and n.height == RUNNING then
      pad = 0
    elseif n.id == GLUE then
      if not n.leader and n.stretch > 0 and (n.stretch_order or 0) > 0 then
        break
      end
      pad = pad + n.width
    elseif n.id == KERN then
      pad = pad + n.kern
    elseif not (n.id == WHATSIT or n.id == PENALTY or (n.id == RULE and n.width == 0)
        or ((n.id == HLIST or n.id == VLIST) and (not n.head or n.width == 0))) then
      -- (The row's strut is a rule or a box of no width.)
      break
    end
    n = first and n.next or n.prev
  end
  return math.max(pad, 0)
end

-- The colour of a cell's background (colortbl's \rowcolor, \cellcolor,
-- \columncolor: leaders of a vertical rule in a colour), as RRGGBB, or
-- nil.
local function background(cell)
  local color
  for m in node.traverse(cell.head) do
    if m.id == WHATSIT and type(m.data) == "string" then
      local d = m.data
      local r, g, b = d:match("^%s*([%d.]+)%s+([%d.]+)%s+([%d.]+)%s+rg")
      local k = d:match("^%s*([%d.]+)%s+g")
      local cy, ma, ye, kk = d:match("^%s*([%d.]+)%s+([%d.]+)%s+([%d.]+)%s+([%d.]+)%s+k")
      if r then
        color = { tonumber(r), tonumber(g), tonumber(b) }
      elseif cy then
        local w = 1 - tonumber(kk)
        color = { (1 - tonumber(cy)) * w, (1 - tonumber(ma)) * w, (1 - tonumber(ye)) * w }
      elseif k then
        color = { tonumber(k), tonumber(k), tonumber(k) }
      end
    elseif m.id == GLUE and m.leader and m.leader.id == RULE and m.leader.height == RUNNING
        and color then
      return string.format("%02X%02X%02X", math.floor(color[1] * 255 + 0.5),
        math.floor(color[2] * 255 + 0.5), math.floor(color[3] * 255 + 0.5))
    elseif not (m.id == GLUE or m.id == KERN or m.id == WHATSIT) then
      color = nil
    end
  end
  return nil
end

-- The vertical extent below the baseline of a cell's \multirow: a list
-- of no height and depth whose content reaches lower (0 if none).
local function reach(c)
  local low = 0
  for m in node.traverse(c.head) do
    if m.id == VLIST and m.height == 0 and m.depth == 0 and m.head then
      local pos = 0
      for k in node.traverse(m.head) do
        if k.id == GLUE then
          pos = pos + k.width
        elseif k.id == KERN then
          pos = pos + k.kern
        elseif k.id == HLIST or k.id == VLIST or k.id == RULE then
          pos = pos + k.height + k.depth
        end
        low = math.max(low, pos)
      end
    end
  end
  return low
end

-- The vertical size of a node of a vertical list.
local function vsize(m)
  if m.id == HLIST or m.id == VLIST or m.id == RULE then
    return m.height + m.depth
  elseif m.id == GLUE then
    return m.width
  elseif m.id == KERN then
    return m.kern
  end
  return 0
end

local PT = 65536

-- The rows and cells of a tabular's alignment, marked: /ODF <</R (row)
-- /T t /B b /Tw w /Bw w /H h>> (rules above and below: 2 for a double
-- rule; their thickness; the row's height), /ODF <</R (cell) /S span /L l
-- /Rr r /T t /B b /V rows /PL l /PR r /Bg (RRGGBB)>> (columns spanned,
-- rules left and right, 2 for a double rule; rules above and below the
-- cell alone, \cline's; rows spanned, \multirow's; the space between
-- its edges and its content; its background, colortbl's; /R is the
-- role). The
-- cells a cell spans are empty boxes in LuaTeX. A row of \cline's rules
-- alone is not a row.
local function mark_rows(h)
  local found = false
  for n in node.traverse(h) do
    if n.id == VLIST and n.head then
      local rows, rules, width = {}, 0, 0
      local pending -- the columns a \cline rules, for the next row
      local function cells_of(box)
        -- Every box of the row is a column: a cell, or an empty box a
        -- cell spans (not of subtype cell in LuaTeX).
        local cells, col = {}, 1
        for c in node.traverse_id(HLIST, box.head) do
          if (c.subtype == CELL and c.head) or #cells == 0 then
            cells[#cells + 1] = { box = c, span = 1, col = col }
          else
            cells[#cells].span = cells[#cells].span + 1
          end
          col = col + 1
        end
        return cells
      end
      for m in node.traverse(n.head) do
        if m.id == HLIST and m.subtype == ALIGNMENT then
          local cells = cells_of(m)
          local ruled, only = {}, true
          local any = false
          for _, c in ipairs(cells) do
            local r, o = rule_cell(c.box)
            only = only and o
            if r then
              any = true
              for k = c.col, c.col + c.span - 1 do ruled[k] = true end
            end
          end
          if any and only then
            pending = ruled
            if #rows > 0 then rows[#rows].below = ruled end
          else
            rows[#rows + 1] = { box = m, top = rules, topw = width, cells = cells, above = pending }
            pending = nil
          end
          rules, width = 0, 0
        elseif m.id == RULE then
          rules = rules + 1
          width = math.max(width, m.height + m.depth)
        end
      end
      for i, row in ipairs(rows) do
        found = true
        local last = i == #rows
        local below = last and row.below or nil
        for _, c in ipairs(row.cells) do
          local function hit(set)
            if not set then return false end
            for k = c.col, c.col + c.span - 1 do
              if set[k] then return true end
            end
            return false
          end
          -- \multirow: the following rows its content reaches.
          local v = 1
          local low = c.box.head and reach(c.box) or 0
          if low > row.box.depth + PT then
            local pos = row.box.depth
            local m = row.box.next
            local j = i + 1
            while m and rows[j] do
              if m == rows[j].box then
                if pos + PT < low then v = v + 1 else break end
                j = j + 1
              end
              pos = pos + vsize(m)
              m = m.next
            end
          end
          local bg = c.box.head and background(c.box)
          wrap(c.box, string.format(
            "/ODF <</R (cell) /S %d /L %d /Rr %d /T %d /B %d /V %d /PL %s /PR %s%s>> BDC",
            c.span, c.box.head and vrules(c.box, true) or 0, c.box.head and vrules(c.box, false) or 0,
            hit(row.above) and 1 or 0, hit(below) and 1 or 0, v,
            num(c.box.head and padding(c.box, true) or 0), num(c.box.head and padding(c.box, false) or 0),
            bg and (" /Bg (" .. bg .. ")") or ""))
        end
        wrap(row.box, string.format("/ODF <</R (row) /T %d /B %d /Tw %s /Bw %s /H %s>> BDC",
          math.min(row.top, 2), last and math.min(rules, 2) or 0, num(row.topw),
          num(last and width or 0), num(row.box.height + row.box.depth)))
      end
    elseif n.id == HLIST and n.head and mark_rows(n.head) then
      found = true
    end
  end
  return found
end

-- Whether a list holds a title page's parts (in a tabular).
local function holds_title(h)
  for n in node.traverse(h) do
    if n.id == WHATSIT and n.subtype == LITERAL and n.data then
      local role = n.data:match("^/ODF <</R %((%a+)%)")
      if role == "doctitle" or role == "subtitle" or role == "author" or role == "institute"
          or role == "date" then
        return true
      end
    end
    if (n.id == HLIST or n.id == VLIST) and n.head and holds_title(n.head) then
      return true
    end
  end
  return false
end

-- The list `head` of a tabular marked as a table, its rows and cells
-- marked: a formula with /Table 1 or, when it holds text (paragraphs), a
-- (table). Nothing for a title page's parts (in a tabular) or a list
-- without an alignment. Returns the list's new head and whether it is a
-- table.
local function mark_tabular(head)
  if holds_title(head) or not mark_rows(head) then
    return head, false
  end
  local open = holds_text(head) and "/ODF <</R (table)>> BDC"
    or ("/ODF <</R (" .. (built(head) and "mathc" or "math") .. ") /Table 1>> BDC")
  head = node.insert_before(head, head, literal(open))
  node.insert_after(head, node.tail(head), literal("EMC"))
  return head, true
end

-- What a cell holds: a formula, only text, or nothing.
local function cell_kind(h)
  local kind
  for n in node.traverse(h) do
    if n.id == WHATSIT and n.subtype == LITERAL and n.data
        and n.data:find("^/ODF <</R %(math") then
      return "formula"
    elseif n.id == GLYPH then
      kind = "text"
    elseif (n.id == HLIST or n.id == VLIST) and n.head then
      local k = cell_kind(n.head)
      if k == "formula" then
        return k
      end
      kind = kind or k
    end
  end
  return kind
end

-- Whether the displayed list `head` is one row with a formula and, at its
-- end, a text: amsmath's split in an equation, and the number.
local function numbered(head)
  local rows, cells = 0, {}
  for v in node.traverse(head) do
    if v.id == GLYPH or v.id == RULE or v.id == HLIST and v.head and cell_kind(v.head) then
      return false
    elseif v.id == VLIST then
      for r in node.traverse(v.head) do
        if r.id == HLIST then
          if r.subtype ~= ALIGNMENT then
            return false
          end
          rows = rows + 1
          for c in node.traverse(r.head) do
            if c.id == HLIST then
              cells[#cells + 1] = c.head and cell_kind(c.head)
            end
          end
        end
      end
    end
  end
  return rows == 1 and #cells > 1 and cells[1] == "formula" and cells[#cells] == "text"
end

luatexbase.add_to_callback("post_mlist_to_hlist_filter", function(head, display)
  -- The formula's transcription (retex-math.lua).
  local formula = retexodf.formula
  retexodf.formula = nil
  if not head then
    return head
  end
  -- A tabular set in mathematics (LaTeX before 2026-06-01) is a table.
  local env = token.get_macro("@currenvir") or ""
  if display ~= "display" and env:find("^tabular") then
    local table
    head, table = mark_tabular(head)
    if table then
      return head
    end
  end
  -- Formulas; not lists that hold text (paragraphs, a title page's parts).
  if holds_text(head) then
    return head
  end
  -- Nor an alignment that sets the number beside the formula.
  if retexodf.text and display == "display" and numbered(head) then
    return head
  end
  local role = display == "display" and "mathd" or (built(head) and "mathc" or "math")
  if role == "mathc" and underline(head) then
    role = "uline"
  end
  formula = formula and role ~= "uline" and not token.get_macro("retexodf@inurl") and " /F (" .. formula .. ")" or ""
  head = node.insert_before(head, head, literal("/ODF <</R (" .. role .. ")" .. formula .. ">> BDC"))
  node.insert_after(head, node.tail(head), literal("EMC"))
  return head
end, "retexodf.math")

local MATH = node.id("math")

-- The box `n` of a tabular, at its end. LaTeX from 2026-06-01 sets
-- tabulars in text (with \vcenter@text), not in mathematics: their boxes
-- are marked here. Those set in mathematics (math nodes in the box) were
-- marked as formulas.
function retexodf.tabular(n)
  local box = tex.getbox(n)
  local env = token.get_macro("@currenvir") or ""
  if not box or not box.head or not env:find("^tabular") then
    return
  end
  for m in node.traverse(box.head) do
    if m.id == MATH then
      return
    end
  end
  box.head = mark_tabular(box.head)
end

-- The vertical list each paragraph was set in (the frame's body, a
-- column, a block's body) gets a number, written in the paragraphs'
-- marks as /V: paragraphs of one list make one text frame. The lists are
-- numbered in the order of the page, counting only those that hold
-- paragraphs, so that the pages of a frame number them alike.
local function number_lists(head, state)
  local here
  for n in node.traverse(head) do
    if n.id == HLIST and n.head then
      local b = n.head
      if b.id == WHATSIT and b.subtype == LITERAL and b.data
          and b.data:find("^/ODF <</R %(p%)") and not b.data:find("/V ", 1, true) then
        if not here then
          state.n = state.n + 1
          here = state.n
        end
        b.data = b.data:gsub(">> BDC$", string.format(" /V %d>> BDC", here))
      end
      number_lists(n.head, state)
    elseif n.id == VLIST and n.head then
      number_lists(n.head, state)
    end
  end
end

-- Whether a switch of LaTeX is on: \if@twoside (a two-sided document),
-- \if@twocolumn.
local function switch(name)
  local t, yes = token.create(name), token.create("iftrue")
  return t.cmdname == yes.cmdname and t.mode == yes.mode
end

-- The natural height of the page the output routine was given (\box255
-- without its stretch and shrink): with \outputpenalty at shipout, it
-- tells a page that a forced break (\newpage, \clearpage) ended early,
-- whose last line stretched glue (\vspace*{\stretch{1}}, \vfill) may have
-- pushed to the bottom.
local natural = 0
luatexbase.add_to_callback("pre_output_filter", function(head)
  natural = 0
  if head then
    local b = node.vpack(node.copy_list(head))
    natural = b.height + b.depth
    node.flush_node(b)
  end
  return true
end, "retexodf.natural")

-- TeX's rules (text documents): \rule, \vrule, \hrule and the rules of
-- leaders (\hrulefill) that the conversion does not draw or convert
-- otherwise (the rules of tables, \fbox's frames, formulas, pictures,
-- labels, tcolorbox's frames, alignments) are marked (picture) with
-- /Rule 1 one by one, so that each is a picture in its line or between
-- paragraphs; the rules of leaders with /Leader 1 too. Rules without
-- width or height (struts) are not, nor those the output routine makes
-- (attribute retexodf@norule): the footnotes' rule, the rules of running
-- heads and feet, what is drawn at shipout.
local RUNNING = -1073741824
local NOT_RULES = {
  table = true, row = true, cell = true, fbox = true, framed = true,
  picture = true, math = true, mathc = true, mathd = true, label = true,
  box = true, boxtitle = true, code = true, uline = true,
}
local norule = luatexbase.new_attribute("retexodf@norule")

function retexodf.norule()
  tex.setattribute(norule, 1)
end

local function visible_rule(n)
  if node.has_attribute(n, norule) then
    return false
  end
  if n.id == GLUE then
    return n.leader ~= nil and n.leader.id == RULE
  end
  if n.subtype ~= 0 or n.width == 0 then
    return false
  end
  local h, d = n.height, n.depth
  return h == RUNNING or d == RUNNING or h + d > 0
end

-- The subtypes of the rows and cells of alignments (\halign): their
-- rules are a table's (longtable's \hline between its chunks).
local ALIGN_ROW, ALIGN_CELL = 4, 5

local function find_rules(parent, stack, out, align)
  for n in node.traverse(parent.head) do
    if n.id == WHATSIT and n.subtype == LITERAL and n.data then
      local role = n.data:match("^/ODF <</R %((%a+)%)")
      if n.data == "EMC" then
        stack[#stack] = nil
      elseif n.data:find("BDC", 1, true) or n.data:find("BMC", 1, true) then
        stack[#stack + 1] = role or ""
      end
    elseif (n.id == HLIST or n.id == VLIST) and n.head then
      find_rules(n, stack, out,
        align or (n.id == HLIST and (n.subtype == ALIGN_ROW or n.subtype == ALIGN_CELL)))
    elseif not align and (n.id == RULE or (n.id == GLUE and parent.id == HLIST))
        and visible_rule(n) then
      local inside = false
      for _, r in ipairs(stack) do
        inside = inside or NOT_RULES[r] or false
      end
      if not inside then
        out[#out + 1] = { parent, n }
      end
    end
  end
end

local function mark_rules(box)
  local found = {}
  find_rules(box, {}, found, false)
  for _, f in ipairs(found) do
    local parent, n = f[1], f[2]
    local leader = n.id == GLUE and " /Leader 1" or ""
    parent.head = node.insert_before(parent.head, n,
      literal("/ODF <</R (picture) /Rule 1" .. leader .. ">> BDC"))
    node.insert_after(parent.head, n, literal("EMC"))
  end
end

-- `text` in a string of a mark.
local function escaped(text)
  return (text:gsub("[\\()]", function(c) return "\\" .. c end))
end

-- Whether font `id` is monospaced (the spaces of verbatim text, which
-- LaTeX keeps from breaking, are ordinary ones and wide), and its size.
local fonts = {}
local function font_info(id)
  local f = fonts[id]
  if not f then
    local d = font.getfont(id) or {}
    local c = d.characters or {}
    local i, m = c[0x69], c[0x6d]
    f = { mono = i and m and i.width == m.width or false, size = d.size or 655360 }
    fonts[id] = f
  end
  return f
end

local MATHNODE = node.id("math")
local DIR = node.id("dir")
local SPACE, XSPACE
for k, v in pairs(node.subtypes("glue")) do
  if v == "spaceskip" then
    SPACE = k
  elseif v == "xspaceskip" then
    XSPACE = k
  end
end

-- Marks the spaces between words that their width does not show (a
-- narrow font's, in a tight line), /R (space), and those where no line
-- may break (`~`, French punctuation, \,), /R (nbsp). The conversion takes
-- the other wide gaps for spaces. Text from right to left is ordered by
-- its places on the page.
local function mark_spaces(parent, rtl)
  -- The last glyph, the content before the current node, and whether a
  -- penalty after it forbids a break.
  local glyph, before, tied
  rtl = rtl or parent.dir == "TRT"
  local math = false
  local n = parent.head
  while n do
    local id, following = n.id, n.next
    if id == GLYPH then
      glyph, before, tied = n, n, false
    elseif id == HLIST or id == VLIST then
      if n.head then
        mark_spaces(n, rtl)
        before = n
      end
      tied = false
    elseif id == MATHNODE then
      math = n.subtype == 0
      before, tied = n, false
    elseif id == DISC or id == RULE then
      before, tied = n, false
    elseif id == DIR then
      if tostring(n.dir):find("TRT") then
        rtl = true
      end
    elseif id == PENALTY then
      tied = n.penalty >= 10000
    elseif (id == GLUE or id == KERN) and parent.id == HLIST and glyph and before
      and not rtl and not math then
      local f = font_info(glyph.font)
      local mark
      if id == KERN then
        -- \, (\thinspace, a sixth of an em)
        if n.subtype == 1 and math_abs(n.kern - f.size / 6) < f.size / 100 then
          mark = "nbsp"
        end
      elseif n.width > 0 and n.subtype <= XSPACE
        and not (node.has_attribute(glyph, url) and before == glyph) then
        local width = node.effective_glue(n, parent)
        -- (\textbf and its like put the space before them back as a skip.)
        local word = n.subtype == SPACE or n.subtype == XSPACE
          or n.width > f.size / 12 and n.width < f.size and n.stretch > 0 and n.shrink > 0
        if tied and width < f.size and (word or width > f.size / 20) then
          mark = "nbsp"
        elseif word and width < f.size / 5 then
          mark = "space"
        end
      end
      if mark and not f.mono then
        -- Text goes on after it.
        local after = following
        while after and (after.id == WHATSIT or after.id == PENALTY or after.id == KERN) do
          after = after.next
        end
        if after and after.id ~= GLUE then
          node.insert_before(parent.head, n, literal("/ODF <</R (" .. mark .. ")>> DP"))
        end
      end
      if id == GLUE then
        tied = false
      end
    end
    n = following
  end
end

-- The texts of footnotes, by number: TeX splits a long one between pages
-- (or columns), which leaves the marks open in it without their ends, and
-- its rest without marks.
local note = luatexbase.new_attribute("retexodf@note")
local noted = 0
-- The marks open where the note of each number was split.
local split = {}

function retexodf.note()
  noted = noted + 1
  tex.setattribute(note, noted)
end

function retexodf.endnote()
  tex.setattribute(note, -0x7FFFFFFF)
end

-- Follows the marks in `n` and in its content: the beginnings of those
-- open are in `open`.
local function follow_marks(n, open)
  if n.id == WHATSIT and n.subtype == LITERAL and n.data then
    if n.data == "EMC" then
      open[#open] = nil
    elseif n.data:find(" BDC", 1, true) then
      open[#open + 1] = n.data
    end
  elseif (n.id == HLIST or n.id == VLIST) and n.head then
    for m in node.traverse(n.head) do
      follow_marks(m, open)
    end
  end
end

-- Ends the marks open at the end of the part of a footnote's text in a
-- page's list, and begins them again (with /Rest 1) before the rest.
local function balance(parent)
  local number, open, last
  local function finish()
    if number then
      split[number] = #open > 0 and open or nil
      for _ = 1, #open do
        parent.head, last = node.insert_after(parent.head, last, literal("EMC"))
      end
    end
    number = nil
  end
  local n = parent.head
  while n do
    local following = n.next
    local a = parent.id == VLIST and node.has_attribute(n, note)
    if a then
      if a ~= number then
        finish()
        number, open = a, split[a] or {}
        for _, data in ipairs(open) do
          data = data:find("/Rest 1", 1, true) and data or data:gsub(">> BDC$", " /Rest 1>> BDC")
          parent.head = node.insert_before(parent.head, n, literal(data))
        end
      end
      follow_marks(n, open)
      last = n
    elseif n.id == HLIST or n.id == VLIST or n.id == RULE then
      finish()
      if n.head then
        balance(n)
      end
    end
    n = following
  end
  finish()
end

luatexbase.add_to_callback("pre_shipout_filter", function(box)
  if box.head then
    number_lists(box.head, { n = 0 })
    if retexodf.text then
      balance(box)
      mark_spaces(box, false)
      mark_rules(box)
    end
  end
  -- LaTeX's text block, from the page's top left corner: the page box
  -- is the side margin and the text width wide, but where what is added
  -- at shipout (geometry's showframe) makes it wider: then the side
  -- margin is LaTeX's, \oddsidemargin, or \evensidemargin on the even
  -- pages of two-sided documents.
  local width = dimen("textwidth")
  if width > 0 and box.head then
    local lang = (token.get_macro("languagename") or "english"):gsub("[^%w]", "")
    local left = box.width - width
    local defined = pcall(function() return tex.dimen["oddsidemargin"] end)
    local margin = dimen("oddsidemargin")
    if switch("if@twoside") and tex.count[0] % 2 == 0 then
      margin = dimen("evensidemargin")
    end
    if defined and left > margin + 65536 then
      left = margin
    end
    local forced = ""
    if tex.outputpenalty <= -10000 then
      forced = " /Nat " .. num(natural)
    end
    if retexodf.text and switch("if@twocolumn") then
      forced = forced .. " /Two 1"
    end
    if retexodf.page then
      forced = forced .. string.format(" /Page (%s)", escaped(retexodf.page))
    end
    local p = literal(string.format("/ODF <</TL %s /TT %s /TW %s /TH %s /Lang (%s)%s>> DP",
      num(left), num(dimen("topmargin") + dimen("headheight") + dimen("headsep")),
      num(width), num(dimen("textheight")), lang, forced))
    box.head = node.insert_before(box.head, box.head, p)
  end
  -- The frames' own count: beamer's frame number stays the same for
  -- frames that are not counted (section pages).
  local frame = count("retexodf@frames")
  local slide = count("beamer@slideinframe")
  -- The pages of a frame with frame breaks are frames of their own.
  local part = count("beamer@autobreakcount") or 0
  if frame and slide then
    local p = literal(string.format("/ODF <</Frame %d /Slide %d /Part %d>> DP", frame, slide, part))
    if box.head then
      box.head = node.insert_before(box.head, box.head, p)
    else
      box.head = p
    end
  end
  return true
end, "retexodf.pages")

-- The text of a box: paragraphs on lines of their own, list items after
-- a bullet (their labels left out).
local GLYPH = node.id("glyph")

local function text_of(head, out, stack)
  for n in node.traverse(head) do
    local skip = false
    for _, k in ipairs(stack) do
      if k == "label" then
        skip = true
      end
    end
    if n.id == GLYPH and not skip then
      if n.components then
        text_of(n.components, out, stack)
      elseif n.char < 0xE000 or (n.char > 0xF8FF and n.char < 0x110000) then
        out[#out + 1] = utf8.char(n.char)
      end
    elseif n.id == GLUE and not skip then
      if #out > 0 and out[#out] ~= " " and out[#out] ~= "\n" then
        out[#out + 1] = " "
      end
    elseif (n.id == HLIST or n.id == VLIST) and n.head then
      text_of(n.head, out, stack)
    elseif n.id == WHATSIT and n.subtype == LITERAL and n.data then
      local role = n.data:match("^/ODF <</R %((%a+)%)")
      if role then
        if role == "p" and #out > 0 then
          out[#out + 1] = "\n"
        elseif role == "label" then
          out[#out + 1] = "\u{2022} "
        end
        stack[#stack + 1] = role
      elseif n.data:find("BDC", 1, true) or n.data:find("BMC", 1, true) then
        stack[#stack + 1] = ""
      elseif n.data == "EMC" then
        stack[#stack] = nil
      end
    end
  end
end

-- beamer's notes of a slide (typeset in box `notes`): a point of role
-- (note) with the text, in the frame's box `frame`.
function retexodf.notes(notes, frame)
  local out = {}
  text_of(tex.getbox(notes).head, out, {})
  local text = table.concat(out):gsub("^%s+", ""):gsub("%s+$", "")
  local box = tex.getbox(frame)
  if text == "" or not box then
    return
  end
  local hex = text:gsub(".", function(c) return string.format("%02X", c:byte()) end)
  local p = literal("/ODF <</R (note) /T <" .. hex .. ">>> DP")
  if box.head then
    box.head = node.insert_before(box.head, box.head, p)
  else
    box.head = p
  end
end

-- A mark of role `role` with key `key` (a label's, a float's type):
-- `kind` BDC (a sequence) or DP (a point).
function retexodf.keyed(role, key, kind)
  node.write(literal(string.format("/ODF <</R (%s) /K (%s)>> %s", role, escaped(key), kind)))
end

-- A chunk of longtable number `id` in box 0 (its rows, set in the
-- vertical list, not in a box): its rows and cells marked, each row a
-- table of its own, with /LT id, which the conversion joins.
function retexodf.longtable(id)
  local box = tex.getbox(0)
  if not box or not box.head or not mark_rows(box) then
    return
  end
  local open = string.format("/ODF <</R (table) /LT %d>> BDC", id)
  for r in node.traverse_id(HLIST, box.head) do
    local h = r.head
    if r.subtype == ALIGNMENT and h and h.id == WHATSIT and h.subtype == LITERAL
        and h.data:find("^/ODF <</R %(row%)") then
      wrap(r, open)
    end
  end
end

-- The rows of longtable's heads and feet (boxes `first`, `head`, `foot`,
-- `last`): /Hd 1 in the marks of a head's, /Ft 1 of a foot's, /Ft 2 of
-- the last foot's.
function retexodf.longtable_parts(first, head, foot, last)
  for _, part in ipairs({ { first, " /Hd 1" }, { head, " /Hd 1" }, { foot, " /Ft 1" },
      { last, " /Ft 2" } }) do
    local box = tex.getbox(part[1])
    if box and box.head then
      for r in node.traverse_id(HLIST, box.head) do
        local h = r.head
        if h and h.id == WHATSIT and h.subtype == LITERAL and h.data:find("^/ODF <</R %(table%) /LT %d+>>") then
          h.data = h.data:gsub(">> BDC$", part[2] .. ">> BDC")
        end
      end
    end
  end
end

-- tabularray's table in box `n`: a table (its rows and cells are
-- marked by the macros that put them).
function retexodf.tblr(n)
  local box = tex.getbox(n)
  if box then
    wrap(box, "/ODF <</R (table)>> BDC")
  end
end

-- Whether list `h` holds a mark of one of `roles`.
local function holds_role(h, roles)
  for n in node.traverse(h) do
    if n.id == WHATSIT and n.subtype == LITERAL and n.data then
      local role = n.data:match("^/ODF <</R %((%a+)%)")
      if role and roles[role] then
        return true
      end
    end
    if (n.id == HLIST or n.id == VLIST) and n.head and holds_role(n.head, roles) then
      return true
    end
  end
  return false
end

-- A tcolorbox about to be drawn (text documents only): when its upper
-- part (box `upper`) holds paragraphs or verbatim lines, its title (box
-- `title`, if `titled`) is marked (boxtitle), and the picture its frame
-- is drawn in is marked (box) instead of (picture), with the box's
-- geometry: its width /W, rules /Rl /Rr /Rt /Rb, the spaces between them
-- and the upper part's text /Pl /Pr /Pt /Pb and the title's /Tl /Tr /Tt
-- /Tb, its height /H, the corners' radius /Arc (in bp), and its colours
-- (RRGGBB): the interior /Bg, the frame /Fr, the title's background /Tg.
-- Lengths are given in sp.
function retexodf.tcb(upper, title, titled, d, back, frame, titleback)
  local u = tex.getbox(upper)
  if not (u and u.head and holds_role(u.head, { p = true, code = true })) then
    return
  end
  local t = titled and tex.getbox(title)
  if t and t.head then
    wrap(t, "/ODF <</R (boxtitle)>> BDC")
  end
  local keys = { "W", "Rl", "Rr", "Rt", "Rb", "Pl", "Pr", "Pt", "Pb", "Tl", "Tr", "Tt", "Tb", "H",
    "Arc" }
  local props = {}
  for i, k in ipairs(keys) do
    props[#props + 1] = string.format("/%s %s", k, num(d[i]))
  end
  local function color(k, v)
    if v and v:match("^%x%x%x%x%x%x$") then
      props[#props + 1] = string.format("/%s (%s)", k, v:upper())
    end
  end
  color("Bg", back)
  color("Fr", frame)
  if t then
    color("Tg", titleback)
  end
  -- The width of the text there, which the box may fill (in a column).
  props[#props + 1] = "/Hs " .. num(tex.hsize)
  retexodf.box = "/ODF <</R (box) " .. table.concat(props, " ") .. ">> BDC"
  tex.sprint(luatexbase.registernumber("catcodetable@atletter"),
    "\\let\\retexodf@picbegin\\retexodf@boxbegin")
end

-- A part's heading, or one of titlesec's, sectioning command `name` (its hyperref
-- level `toclevel`, if any): the paragraphs typeset until
-- retexodf.ttl_end are its (a part's number and title are two). In a
-- chapter head already marked, nothing.
local LEVELS = { part = -1, chapter = 0, section = 1, subsection = 2, subsubsection = 3,
  paragraph = 4, subparagraph = 5 }
function retexodf.ttl_begin(name, toclevel)
  if retexodf.keep then
    return
  end
  local level = LEVELS[name] or tonumber(toclevel)
  if not level then
    return
  end
  retexodf.heading = level
  retexodf.headings = (retexodf.headings or 0) + 1
  retexodf.keep = true
  retexodf.ttl = true
end

-- Whether \part ends with \secdef: \retexodf@haspart is defined.
function retexodf.has_parts()
  if (token.get_macro("part") or ""):find("\\secdef *\\@part") then
    token.set_macro("retexodf@haspart", "")
  end
end

function retexodf.ttl_end()
  if retexodf.ttl then
    retexodf.keep, retexodf.heading, retexodf.ttl = nil, nil, nil
  end
end

-- The mark of the box found by retexodf.tcb.
function retexodf.boxbegin()
  if retexodf.box then
    node.write(literal(retexodf.box))
    retexodf.box = nil
  end
end

-- Whether a list holds glyphs, or (`rules`) rules, images among them,
-- but struts.
local function holds_glyphs(h, rules)
  for n in node.traverse(h) do
    if n.id == GLYPH or (rules and n.id == RULE and n.width ~= 0)
        or ((n.id == HLIST or n.id == VLIST) and n.head and holds_glyphs(n.head, rules)) then
      return true
    end
  end
  return false
end

-- The current colour as RRGGBB, if it is grey, RGB or CMYK.
local function current_color()
  local c = token.get_macro("current@color") or ""
  -- (xcolor's: \xcolor@{}{<operators>}{<model>}{<values>}.)
  c = c:match("^\\xcolor@%s*{.-}{(.-)}") or c
  local v = {}
  for n, op in c:gmatch("(%S+)%s*(%a*)") do
    if tonumber(n) then
      v[#v + 1] = tonumber(n)
    end
    if op == "g" and #v == 1 then
      v = { v[1], v[1], v[1] }
      break
    elseif op == "rg" and #v == 3 then
      break
    elseif op == "k" and #v == 4 then
      local k = 1 - v[4]
      v = { (1 - v[1]) * k, (1 - v[2]) * k, (1 - v[3]) * k }
      break
    elseif op ~= "" or not tonumber(n) then
      return nil
    end
  end
  if #v ~= 3 then
    return nil
  end
  for i, x in ipairs(v) do
    v[i] = math.floor(math.min(math.max(x, 0), 1) * 255 + 0.5)
  end
  return string.format("%02X%02X%02X", v[1], v[2], v[3])
end

-- The first mark with a ground /Bg among the nodes from `h`.
local function find_ground(h)
  for n in node.traverse(h) do
    if n.id == WHATSIT and n.subtype == LITERAL and n.data
        and n.data:find("^/ODF <</R %(f?box%).*/Ground 1") then
      return n
    end
    local inner = (n.id == HLIST or n.id == VLIST) and n.head and find_ground(n.head)
    if inner then
      return inner
    end
  end
end

-- The mark of \fbox's (and \framebox's) frame around box `box`, of rules
-- `rule` thick at `sep` from it (text documents only): (fbox) around
-- text, (picture) around what holds no text (\includegraphics), whose
-- picture then has the frame, (box) around paragraphs (a \parbox), as a
-- tcolorbox's. The frame of \fcolorbox is added to the mark of its ground
-- (retexodf.ground).
function retexodf.fbox(box, rule, sep)
  local b = tex.getbox(box)
  local color = current_color()
  color = color and string.format(" /Fr (%s)", color) or ""
  local ground = b and b.head and find_ground(b.head)
  if ground then
    ground.data = ground.data:gsub(" /Ground 1", ""):gsub("/W (%S+)", function(w)
      if ground.data:find("(fbox)", 1, true) then
        return "/W " .. num(rule) .. color
      end
      local r = num(rule)
      return string.format("/W %.3f /Rl %s /Rr %s /Rt %s /Rb %s%s", w + 2 * r, r, r, r, r, color)
    end, 1)
    node.write(literal("/ODF <</R (framed)>> BDC"))
    return
  end
  local role = "picture"
  if b and b.head and holds_glyphs(b.head) then
    role = holds_text(b.head) and "box" or "fbox"
  end
  if role == "box" then
    local all = 2 * (rule + sep)
    local r, s = num(rule), num(sep)
    node.write(literal(string.format("/ODF <</R (box) /Hs %s /W %s /H %s /D %s /Rl %s /Rr %s /Rt %s "
      .. "/Rb %s /Pl %s /Pr %s /Pt %s /Pb %s%s>> BDC", num(tex.hsize), num(b.width + all),
      num(b.height + b.depth + all), num(b.depth + rule + sep), r, r, r, r, s, s, s, s, color)))
    return
  end
  node.write(literal(string.format("/ODF <</R (%s) /W %s /S %s%s>> BDC", role, num(rule), num(sep),
    color)))
end

-- The mark of \colorbox's (and \fcolorbox's) box 0, its text at `sep`
-- from its edges, on a ground of the current colour, as above.
function retexodf.ground(sep)
  local b = tex.getbox(0)
  local color = current_color()
  local role = "framed"
  if b and b.head and color then
    role = not holds_glyphs(b.head) and "picture" or holds_text(b.head) and "box" or "fbox"
  end
  local data = string.format("/ODF <</R (%s)", role)
  if role == "picture" and not holds_glyphs(b.head, true) then
    -- (Nothing on it: a rule.)
    data = data .. " /Rule 1"
  elseif role == "box" then
    local s = num(sep)
    data = data .. string.format(" /Ground 1 /Hs %s /W %s /H %s /D %s /Pl %s /Pr %s /Pt %s /Pb %s /Bg (%s)",
      num(tex.hsize), num(b.width), num(b.height + b.depth), num(b.depth), s, s, s, s, color)
  elseif role == "fbox" then
    data = data .. string.format(" /Ground 1 /W 0 /S %s /Bg (%s)", num(sep), color)
  end
  node.write(literal(data .. ">> BDC"))
end

-- Whether what `head` starts draws something besides text: rules, lines
-- of LaTeX's fonts for them, paths, images.
local function holds_drawing(head)
  for n, id, sub in node.traverse(head) do
    if id == node.id("rule") then
      if n.width ~= 0 and (n.height ~= 0 or n.depth ~= 0) then
        return true
      end
    elseif id == node.id("glyph") then
      local f = font.getfont(n.font)
      if f and f.name and (f.name:find("^line") or f.name:find("^lcircle")) then
        return true
      end
    elseif id == node.id("whatsit") then
      if sub == node.subtype("pdf_literal") and not tostring(n.data):find("^/ODF")
        and tostring(n.data) ~= "EMC" then
        return true
      end
    elseif (id == HLIST or id == VLIST) and holds_drawing(n.head) then
      return true
    end
  end
  return false
end

-- After a picture environment: its mark says (framed), nothing, if it
-- holds text only (epigraph's, some letterheads).
function retexodf.drawing()
  local n = tex.nest.top.tail
  local box
  while n do
    if n.id == HLIST then
      box = box or n
    elseif n.id == node.id("whatsit") and n.subtype == node.subtype("pdf_literal")
      and n.data == "/ODF <</R (picture)>> BDC" then
      if box and box.head and holds_glyphs(box.head) and not holds_drawing(box.head) then
        n.data = "/ODF <</R (framed)>> BDC"
      end
      return
    end
    n = n.prev
  end
end

-- The mark of beamer's rounded box (beamerboxesrounded) `width` wide, its
-- colours `back` and `title` (RRGGBB), as a tcolorbox's; /Skin 1: the
-- pictures wider than it are its own.
function retexodf.rounded(width, back, title)
  node.write(literal(string.format("/ODF <</R (box) /Skin 1 /Hs %.3f /W %.3f /Pl 4 /Pr 4 /Pt 2 /Pb 4 "
    .. "/Tl 4 /Tr 4 /Tt 4 /Tb 3 /Bg (%s) /Tg (%s)>> BDC", tex.hsize * bp + 8,
    width * bp + 8, back, title)))
end

-- The colour set by the last \color, for retexodf.listing.
local listing_color
function retexodf.listing_color()
  listing_color = current_color()
end

-- The mark of the frame of a listing (listings' lstlisting): `frame` holds
-- the letters of its sides (or the shapes of frameshape), `d` its left
-- edge from the column's, its width, its rules' thickness and the space
-- between them and the text at the left, the right, the top and the
-- bottom, in sp; `back` whether it has a background, the colour last set.
function retexodf.listing(frame, d, back)
  local rule = current_color()
  local sides = frame:lower()
  local function side(c)
    return num((sides:find(c, 1, true) or sides:find("^[yn]+$")) and d[3] or 0)
  end
  local data = string.format("/ODF <</R (box) /X %s /W %s /Rl %s /Rr %s /Rt %s /Rb %s "
    .. "/Pl %s /Pr %s /Pt %s /Pb %s", num(d[1]), num(d[2]), side("l"), side("r"), side("t"),
    side("b"), num(d[4]), num(d[5]), num(d[6]), num(d[7]))
  if rule then
    data = data .. string.format(" /Fr (%s)", rule)
  end
  if back and listing_color then
    data = data .. string.format(" /Bg (%s)", listing_color)
  end
  node.write(literal(data .. ">> BDC"))
end

local tex_code = [[
\protected\def\retexodf@b#1{\pdfextension literal{/ODF <</R (#1)>> BDC}}%
\protected\def\retexodf@e{\pdfextension literal{EMC}}%
\protected\def\retexodf@k#1#2#3{\directlua{retexodf.keyed("#1", "\luaescapestring{\detokenize\expandafter{#2}}", "#3")}}%
\protected\def\retexodf@capnum{\leavevmode\retexodf@b{capnum}}%
\def\retexodf@part#1#2{\addtobeamertemplate{#1}{\retexodf@b{#2}}{\retexodf@e}}%
\def\retexodf@wrap#1#2{%
  \ifx#1\@empty\else
    \expandafter\let\csname retexodf@#2\endcsname#1%
    \edef#1{\noexpand\leavevmode\noexpand\retexodf@b{#2}\expandafter\noexpand\csname retexodf@#2\endcsname
      \noexpand\retexodf@e}%
  \fi}%
% \maketitle's own \@makefnmark and \@makefntext, which set the marks
% and notes of \thanks (the classes' redefinitions, in its group): a mark
% (fnmark) and a note (fn) with /K (thanks), whose text starts with its
% label.
\def\retexodf@titlemarks{%
  \ifx\@makefnmark\retexodf@fnmarkwrapped\else
    \let\retexodf@titlefnmark\@makefnmark
    \def\@makefnmark{\retexodf@b{fnmark}\retexodf@titlefnmark\retexodf@e}%
  \fi}%
\def\retexodf@thanks{%
  \ifx\@makefntext\retexodf@fntextwrapped\else
    \let\retexodf@thanksfntext\@makefntext
    \long\def\@makefntext##1{\directlua{retexodf.note()}\retexodf@k{fn}{thanks}{BDC}%
      \retexodf@thanksfntext{##1}\par\retexodf@e\directlua{retexodf.endnote()}}%
  \fi}%
\def\retexodf@titlepage{%
  \begingroup
  \retexodf@wrap\inserttitle{doctitle}%
  \retexodf@wrap\insertsubtitle{subtitle}%
  \retexodf@wrap\insertauthor{author}%
  \retexodf@wrap\insertinstitute{institute}%
  \retexodf@wrap\insertdate{date}}%
\newbox\retexodf@notebox
\newcount\retexodf@frames
\def\retexodf@notes{%
  \ifx\beamer@notes\@empty\ifx\beamer@noteitems\@empty\else\retexodf@@notes\fi
  \else\retexodf@@notes\fi}%
\def\retexodf@@notes{%
  \setbox\retexodf@notebox\vbox{\hsize=6in \normalfont\beamer@notes
    \ifx\beamer@noteitems\@empty\else\begin{itemize}\beamer@noteitems\end{itemize}\fi}%
  \directlua{retexodf.notes(\number\retexodf@notebox, \number\beamer@framebox)}}%
\def\retexodf@beamer{%
  \let\retexodf@frame\frame
  \def\frame{\global\advance\retexodf@frames\@ne\retexodf@frame}%
  \let\retexodf@notesend\beamer@framenotesend
  \def\beamer@framenotesend{\retexodf@notes\retexodf@notesend}%
  \retexodf@part{frametitle}{title}%
  \retexodf@part{headline}{header}%
  \retexodf@part{footline}{footer}%
  \retexodf@part{sidebar left}{sidebar}%
  \retexodf@part{sidebar right}{sidebar}%
  \retexodf@part{navigation symbols}{navigation}%
  \retexodf@part{background canvas}{background}%
  \retexodf@part{background}{background}%
  \addtobeamertemplate{title page}{\retexodf@titlepage}{\endgroup}}%
\def\retexodf@pgf{%
  \let\retexodf@bp\pgfsys@beginpicture
  \let\retexodf@ep\pgfsys@endpicture
  \def\pgfsys@beginpicture{\retexodf@picbegin\retexodf@bp}%
  \def\pgfsys@endpicture{\retexodf@ep\retexodf@pice}}%
% A picture is marked (picture); the one a tcolorbox of text is drawn in
% (box) (\retexodf@picbegin is \retexodf@boxbegin for it, see
% retexodf.tcb). Pictures in it start again with (picture).
\def\retexodf@picture{\retexodf@b{picture}\let\retexodf@pice\retexodf@e}%
\let\retexodf@picbegin\retexodf@picture
\def\retexodf@boxbegin{\directlua{retexodf.boxbegin()}\let\retexodf@pice\retexodf@e
  \let\retexodf@picbegin\retexodf@picture}%
% tcolorbox's boxes (text documents only): a box between paragraphs (its
% `before' not empty, which `nobeforeafter' and \tcbox's empty) of its
% natural height is looked at as it is drawn (retexodf.tcb).
\def\retexodf@sp#1{\number\dimexpr#1\relax}%
\def\retexodf@hex#1#2{\extractcolorspec{#1}\retexodf@spec
  \expandafter\convertcolorspec\retexodf@spec{HTML}#2}%
\def\retexodf@tcbbox{%
  \iftcb@fixedheight\else\ifx\kvtcb@beforebox\@empty\else
    \retexodf@hex{tcbcolback}\retexodf@cback
    \retexodf@hex{tcbcolframe}\retexodf@cframe
    \retexodf@hex{tcbcolbacktitle}\retexodf@ctitle
    \directlua{retexodf.tcb(\number\tcb@upperbox, \number\tcb@titlebox,
      \iftcb@hasTitle true\else false\fi, {\retexodf@sp\kvtcb@width,
      \retexodf@sp\kvtcb@left@rule, \retexodf@sp\kvtcb@right@rule,
      \retexodf@sp\kvtcb@top@rule, \retexodf@sp\kvtcb@bottom@rule,
      \retexodf@sp{\kvtcb@boxsep+\kvtcb@leftupper},
      \retexodf@sp{\kvtcb@boxsep+\kvtcb@rightupper},
      \retexodf@sp{\kvtcb@boxsep+\kvtcb@top}, \retexodf@sp{\kvtcb@boxsep+\kvtcb@bottom},
      \retexodf@sp{\kvtcb@boxsep+\kvtcb@lefttitle},
      \retexodf@sp{\kvtcb@boxsep+\kvtcb@righttitle},
      \retexodf@sp{\kvtcb@boxsep+\kvtcb@toptitle},
      \retexodf@sp{\kvtcb@boxsep+\kvtcb@bottomtitle},
      \ifdefined\tcb@height\retexodf@sp\tcb@height\else 0\fi,
      \retexodf@sp\kvtcb@arc}, "\retexodf@cback", "\retexodf@cframe", "\retexodf@ctitle")}%
  \fi\fi}%
\def\retexodf@tcb{\AddToHook{env/tcb@drawing/begin}{\retexodf@tcbbox}}%
% fancyvrb's lines (Verbatim and the environments built on it): each
% line marked (code), with the list's left margin /X in bp; LaTeX's
% verbatim: its lines' paragraphs marked /C 1 (\retexodf@code defined).
\def\retexodf@inbp#1{\strip@pt\dimexpr(#1)*7200/7227\relax}%
\def\retexodf@fancyvrb{%
  \let\retexodf@fvline\FV@ListProcessLine
  \def\FV@ListProcessLine##1{\hbox{\pdfextension literal{/ODF <</R (code) /X
    \retexodf@inbp{\leftmargin}>> BDC}\retexodf@fvline{##1}\retexodf@e}}}%
% What only the text documents mark: tcolorbox's boxes, verbatim lines,
% the frames of \fbox and \framebox (and of xcolor's \fcolorbox), the
% grounds of \colorbox; the
% rules that the output routine makes (running heads and feet, the
% footnotes' rule, what is drawn at shipout: geometry's showframe) are
% left out of the rules marked at shipout.
\def\retexodf@textdoc{%
  \ifdefined\AddToHook\@ifpackageloaded{tcolorbox}{\retexodf@tcb}{}\fi
  \ifdefined\FV@ListProcessLine\retexodf@fancyvrb\fi
  \ifdefined\@verbatim\retexodf@verbatim\fi
  \ifdefined\lst@AddToHook\retexodf@listings\fi
  \ifdefined\@frameb@x\retexodf@frameb@x\fi
  \ifdefined\XC@frameb@x\retexodf@xcframeb@x\fi
  \ifdefined\color@block\retexodf@colorblock\fi
  \ifdefined\framelatex\else\let\frame\retexodf@frame\fi
  \ifdefined\openbox\retexodf@openbox\fi
  \AddToHook{env/picture/before}{\leavevmode\retexodf@b{picture}}%
  \AddToHook{env/picture/after}{\directlua{retexodf.drawing()}\retexodf@e}%
  \ifdefined\beamerboxesrounded\retexodf@roundedboxes\fi
  \output\expandafter{\expandafter\retexodf@norule\the\output}}%
\protected\def\retexodf@norule{\directlua{retexodf.norule()}}%
% LaTeX's \frame, of four rules: \fbox's.
\protected\long\def\retexodf@frame#1{{\fboxsep\z@\fboxrule\@wholewidth\fbox{#1}}}%
% The box at the end of amsthm's proofs, of four rules: one picture.
\def\retexodf@openbox{%
  \let\retexodf@obox\openbox
  \def\openbox{\leavevmode\retexodf@b{picture}\retexodf@k{alt}{□}{DP}\retexodf@obox\retexodf@e}}%
\def\retexodf@frameb@x{%
  \let\retexodf@framebx\@frameb@x
  \def\@frameb@x##1{\directlua{retexodf.fbox(\number\@tempboxa, \number\fboxrule,
    \number\fboxsep)}\retexodf@framebx{##1}\retexodf@e}}%
\def\retexodf@xcframeb@x{%
  \let\retexodf@xcframebx\XC@frameb@x
  \def\XC@frameb@x##1{\directlua{retexodf.fbox(\number\@tempboxa, \number\fboxrule,
    \number\fboxsep)}\retexodf@xcframebx{##1}\retexodf@e}}%
% The ground of \colorbox and \fcolorbox (\color@b@x), drawn in a group
% that ends after their text.
\def\retexodf@colorblock{%
  \let\retexodf@colorb@x\color@b@x
  \let\retexodf@block\color@block
  \long\def\color@b@x##1##2##3{\leavevmode\begingroup
    \edef\retexodf@sep{\number\fboxsep}%
    \def\color@block{\directlua{retexodf.ground(\retexodf@sep)}\aftergroup\retexodf@e
      \retexodf@block}%
    \retexodf@colorb@x{##1}{##2}{\let\color@block\retexodf@block##3}\endgroup}}%
% beamer's rounded boxes (blocks): marked (box), their titles (boxtitle).
\def\retexodf@roundedboxes{%
  \let\retexodf@boxesrounded\beamerboxesrounded
  \let\retexodf@endboxesrounded\endbeamerboxesrounded
  \def\beamerboxesrounded{\@ifnextchar[\retexodf@rounded{\retexodf@rounded[]}}%
  \def\endbeamerboxesrounded{\retexodf@endboxesrounded\retexodf@e}}%
\def\retexodf@rounded[#1]#2{%
  \begingroup
    \setkeys{beamerboxes}{upper=block title,lower=block body,width=\textwidth,shadow=false}%
    \setkeys{beamerboxes}{#1}%
    {\usebeamercolor{\bmb@upper}\retexodf@hex{bg}\retexodf@cback
      \global\let\retexodf@ctitle\retexodf@cback}%
    \usebeamercolor{\bmb@lower}\retexodf@hex{bg}\retexodf@cback
    \directlua{retexodf.rounded(\retexodf@sp\bmb@width, "\retexodf@cback", "\retexodf@ctitle")}%
  \endgroup
  \retexodf@boxesrounded[#1]{\if\relax\detokenize{#2}\relax\else
    \retexodf@b{boxtitle}#2\par\retexodf@e\fi}}%
% listings' displayed listings: their lines are those of a verbatim text,
% in a (box) if they have a frame or a background, whose rules are not
% pictures.
\def\retexodf@listings{%
  \lst@AddToHook{PreInit}{\let\retexodf@listingend\relax
    \lst@ifdisplaystyle\lst@ifbox\else\retexodf@listing\fi\fi}%
  \lst@AddToHook{DeInit}{\retexodf@listingend}}%
\def\retexodf@listing{\def\retexodf@code{l}\retexodf@norule
  \ifx\lst@frame\@empty\ifx\lst@bkgcolor\@empty\else\retexodf@listingbox\fi
  \else\retexodf@listingbox\fi}%
\def\retexodf@listingbox{\let\retexodf@listingend\retexodf@e
  {\lst@bkgcolor\directlua{retexodf.listing_color()}}%
  {\@tempdima\ifx\lst@frame\@empty\z@\else\dimexpr\lst@framerulewidth\relax\fi
    \@tempdimb\dimexpr\lst@frametextsep\relax
    \lst@rulecolor\directlua{retexodf.listing("\lst@frame", {%
      \retexodf@sp{\@totalleftmargin-\lst@framexleftmargin-\@tempdima-\@tempdimb},
      \retexodf@sp{\linewidth+\lst@framexleftmargin+\lst@framexrightmargin
        +2\@tempdima+2\@tempdimb},
      \retexodf@sp\@tempdima, \retexodf@sp{\@tempdimb+\lst@framexleftmargin},
      \retexodf@sp{\@tempdimb+\lst@framexrightmargin},
      \retexodf@sp{\@tempdimb+\lst@framextopmargin},
      \retexodf@sp{\@tempdimb+\lst@framexbottommargin}},
      \ifx\lst@bkgcolor\@empty false\else true\fi)}}}%
\def\retexodf@verbatim{%
  \let\retexodf@atverbatim\@verbatim
  \def\@verbatim{\retexodf@atverbatim\def\retexodf@code{}}}%
\let\retexodf@item\@item
\def\@item[#1]{\retexodf@item[{\retexodf@b{label}#1\retexodf@e}]}%
% The notes that are not LaTeX's footnotes: a mark (fnmark), or a point
% (notemark) where the text prints none, and a text (fn), both with /K
% and the same key: (end:label) for end notes, (side:label), (par:label)
% and (margin:number) for those of the margins and of paragraphs. What
% else the list of end notes prints (its heading) is in fn, /K (list).
\newcount\retexodf@margins
\let\retexodf@given\@empty
\def\retexodf@notein#1{\protected@edef\retexodf@name{#1}%
  \directlua{retexodf.note()}\retexodf@k{fn}{\retexodf@name}{BDC}}%
\def\retexodf@noteout{\par\retexodf@e\directlua{retexodf.endnote()}}%
\def\retexodf@outnote{\directlua{retexodf.endnote()}}%
\def\retexodf@inlist{\retexodf@notein{list}}%
% (The heading of the list, which goes, is in no table of contents.)
\def\retexodf@untoc{\def\addcontentsline##1##2##3{}}%
\def\retexodf@marked#1#2{\protected@edef\retexodf@name{#1}%
  \leavevmode\retexodf@k{fnmark}{\retexodf@name}{BDC}#2\retexodf@e}%
% The point of a marginal note, before the space before it: the commands
% look at this space.
\def\retexodf@point{\global\advance\retexodf@margins\@ne
  \xdef\retexodf@given{margin:\the\retexodf@margins}%
  \ifhmode\ifdim\lastskip>\z@
    \skip@\lastskip\unskip\retexodf@k{notemark}{\retexodf@given}{DP}\hskip\skip@
  \else\retexodf@k{notemark}{\retexodf@given}{DP}\fi
  \else\retexodf@k{notemark}{\retexodf@given}{DP}\fi}%
\def\retexodf@othernotes{%
  % What the output routines make on the way is not a part of the note:
  % the list of end notes is in the text, where pages end.
  \output\expandafter{\expandafter\retexodf@outnote\the\output}%
  \ifdefined\multi@column@out
    \let\retexodf@multicolumn\multi@column@out
    \def\multi@column@out{\retexodf@outnote\retexodf@multicolumn}%
    \let\retexodf@balancecolumns\balance@columns@out
    \def\balance@columns@out{\retexodf@outnote\retexodf@balancecolumns}%
  \fi
  \ifdefined\marginpar
    \let\retexodf@marginpar\marginpar
    \protected\def\marginpar{\ifmmode\expandafter\retexodf@marginpar\else
      \ifx\retexodf@given\@empty\retexodf@point\fi
      \expandafter\retexodf@mpar\fi}%
    \def\retexodf@mpar{\@ifnextchar[\retexodf@xmpar\retexodf@ympar}%
    \long\def\retexodf@xmpar[##1]##2{\let\retexodf@key\retexodf@given
      \global\let\retexodf@given\@empty
      \expandafter\retexodf@mparkey\expandafter{\retexodf@key}{##1}{##2}}%
    \long\def\retexodf@ympar##1{\let\retexodf@key\retexodf@given
      \global\let\retexodf@given\@empty
      \expandafter\retexodf@mparone\expandafter{\retexodf@key}{##1}}%
    \long\def\retexodf@mparkey##1##2##3{%
      \retexodf@marginpar[{\retexodf@notein{##1}##2\retexodf@noteout}]%
        {\retexodf@notein{##1}##3\retexodf@noteout}}%
    \long\def\retexodf@mparone##1##2{%
      \retexodf@marginpar{\retexodf@notein{##1}##2\retexodf@noteout}}%
  \fi
  % (marginnote: the box it puts beside the line.)
  \ifdefined\mn@vadjust
    \let\retexodf@marginnote\marginnote
    \def\marginnote{\ifmmode\else\ifx\retexodf@given\@empty\retexodf@point\fi\fi
      \retexodf@marginnote}%
    \def\retexodf@mnbox##1##2{\ifx\retexodf@given\@empty##1{##2}\else
      \let\retexodf@key\retexodf@given\global\let\retexodf@given\@empty
      ##1{\retexodf@notein{\retexodf@key}##2\retexodf@noteout}\fi}%
    \let\retexodf@mnvadjust\mn@vadjust
    \def\mn@vadjust{\retexodf@mnbox\retexodf@mnvadjust}%
    \let\retexodf@mnvlap\mn@vlap
    \def\mn@vlap{\retexodf@mnbox\retexodf@mnvlap}%
  \fi
  % (marginalia.)
  \ifcsname __marginalia_process_item:nn\endcsname
    \expandafter\let\expandafter\retexodf@marginalia\csname __marginalia_process_item:nn\endcsname
    \long\expandafter\def\csname __marginalia_process_item:nn\endcsname##1##2{%
      \ifmmode\retexodf@marginalia{##1}{##2}\else
        \retexodf@point\let\retexodf@key\retexodf@given\global\let\retexodf@given\@empty
        \retexodf@marginalia{##1}{\retexodf@notein{\retexodf@key}##2\retexodf@noteout}\fi}%
  \fi
  % (sidenotes: its own marks; a comma between two of them is none.)
  \ifcsname @sidenotes@thesidenotemark\endcsname
    \let\retexodf@sidemark\@sidenotes@thesidenotemark
    \def\retexodf@comma{,}%
    \def\@sidenotes@thesidenotemark##1{\protected@edef\retexodf@name{##1}%
      \ifx\retexodf@name\retexodf@comma\retexodf@sidemark{##1}\else
        \retexodf@marked{side:##1}{\retexodf@sidemark{##1}}\fi}%
    \let\retexodf@sidetext\sidenotetext
    % (A new command: a \let copy of one of xparse's has the original's
    % code.)
    \DeclareDocumentCommand\retexodf@sidenotetext{o o +m}{%
      \IfNoValueTF{##1}{\xdef\retexodf@given{side:\thesidenote}}{%
        \protected@edef\retexodf@name{##1}%
        \ifx\retexodf@name\@empty\xdef\retexodf@given{side:\thesidenote}\else
          \protected@xdef\retexodf@given{side:##1}\fi}%
      \retexodf@sidetext[##1][##2]{##3}%
      \global\let\retexodf@given\@empty}%
    \let\sidenotetext\retexodf@sidenotetext
  \fi
  % (parnotes: each text a paragraph.)
  \ifdefined\PN@parnote@real
    \long\def\PN@parnote@real##1##2{%
      \retexodf@marked{par:##1}{\parnotemark{##1}}%
      \g@addto@macro\PN@text{\retexodf@parnote{##1}{##2}}}%
    \long\def\retexodf@parnote##1##2{\par\begingroup\retexodf@notein{par:##1}%
      \phantomsection\def\@currentlabel{##1}##2\retexodf@noteout\endgroup}%
  \fi
  \ifdefined\theendnotes\ifdefined\enoteformat\ifdefined\@endnotemark
    \let\retexodf@endnotemark\@endnotemark
    \def\@endnotemark{\let\retexodf@makeenmark\makeenmark
      \def\makeenmark{\retexodf@marked{end:\@theenmark}{\retexodf@makeenmark}}%
      \retexodf@endnotemark\let\makeenmark\retexodf@makeenmark}%
    \let\retexodf@theendnotes\theendnotes
    \def\theendnotes{\par\begingroup\retexodf@untoc
      \let\retexodf@enoteformat\enoteformat
      \def\enoteformat{\retexodf@e\retexodf@notein{end:\@theenmark}\retexodf@enoteformat}%
      \let\retexodf@enoteheading\enoteheading
      \def\enoteheading{\let\retexodf@endanenote\@endanenote
        \def\@endanenote{\par\retexodf@e\retexodf@endanenote\retexodf@inlist}%
        \retexodf@enoteheading}%
      \retexodf@inlist\retexodf@theendnotes\retexodf@noteout\endgroup}%
  \fi\fi\fi
  % (memoir and pagenote.)
  \ifdefined\notenumintext
    \let\retexodf@notenumintext\notenumintext
    \def\notenumintext##1{\retexodf@marked{end:##1}{\retexodf@notenumintext{##1}}}%
  \fi
  \ifdefined\startnoteentrystart
    \let\retexodf@startnoteentry\startnoteentrystart
    % (A note with an identifier, \pagenote[id], has no mark in the text:
    % its key is the name of its place.)
    \def\startnoteentrystart##1##2##3{\par\retexodf@e
      \@ifmtarg{##2}{\retexodf@notein{end:##1}}{\retexodf@notein{end:[##3}}%
      \aftergroup\retexodf@inlist\retexodf@startnoteentry{##1}{##2}{##3}}%
    \let\retexodf@wrpnote\m@m@wrpnote
    \newcommand\retexodf@pagenote[2][]{%
      \@ifmtarg{##1}{}{\protected@edef\retexodf@name{%
          end:[pagenote\the\numexpr\value{pagenoteshadow}+1\relax-\thesheetsequence}%
        \retexodf@k{notemark}{\retexodf@name}{DP}}%
      \retexodf@wrpnote[{##1}]{##2}}%
    \let\m@m@wrpnote\retexodf@pagenote
    \let\retexodf@endnoteentry\endnoteentryend
    \def\endnoteentryend{\retexodf@endnoteentry\par\retexodf@e}%
    \let\retexodf@printpagenotes\mem@printpagenotes
    \def\mem@printpagenotes##1{\par\begingroup\retexodf@untoc\retexodf@inlist
      \retexodf@printpagenotes{##1}\retexodf@noteout\endgroup}%
  \else\ifdefined\noteentry\ifdefined\@sprintnotes
    \let\retexodf@noteentry\noteentry
    \long\def\noteentry##1##2##3##4{\par\retexodf@e\begingroup\retexodf@notein{end:##1}%
      \retexodf@noteentry{##1}{##2}{##3}{##4}\par\retexodf@e\endgroup\retexodf@inlist}%
    \let\retexodf@printnotes\@printnotes
    \def\@printnotes{\par\begingroup\retexodf@untoc\retexodf@inlist
      \retexodf@printnotes\retexodf@noteout\endgroup}%
    \let\retexodf@sprintnotes\@sprintnotes
    \def\@sprintnotes{\par\begingroup\retexodf@untoc\retexodf@inlist
      \retexodf@sprintnotes\retexodf@noteout\endgroup}%
  \fi\fi\fi}%
% \maketitle's parts are marked in classes known to typeset them alike.
\let\retexodf@title\@empty
\def\retexodf@titled#1{\@ifclassloaded{#1}{\def\retexodf@title{#1}}{}}%
\def\retexodf@heading#1{\directlua{retexodf.heading = \number#1
  retexodf.headings = (retexodf.headings or 0) + 1}}%
% LaTeX's \and, between the tabulars of two authors: each has a mark
% and starts a line.
\def\retexodf@and{\end{tabular}\hskip 1em \@plus.17fil%
  \begin{tabular}[t]{c}}%
\def\retexodf@latex{%
  \retexodf@titled{article}\retexodf@titled{report}\retexodf@titled{book}%
  \retexodf@titled{IEEEtran}\retexodf@titled{scrartcl}\retexodf@titled{scrreprt}%
  \retexodf@titled{scrbook}%
  \ifx\retexodf@title\@empty\else
    \let\retexodf@maketitle\maketitle
    \expandafter\ifx\csname and \endcsname\retexodf@and
      \def\and{\retexodf@e\end{tabular}\\%
        \begin{tabular}[t]{c}\retexodf@b{author}}\fi
    \def\maketitle{\retexodf@wrap\@title{doctitle}\retexodf@wrap\@author{author}%
      \retexodf@wrap\@date{date}\retexodf@maketitle}%
  \fi
  \ifdefined\@maketitle
    \let\retexodf@innertitle\@maketitle
    \def\@maketitle{\retexodf@titlemarks\retexodf@innertitle\retexodf@thanks}%
  \fi
  \ifdefined\@startsection
    \let\retexodf@startsection\@startsection
    \def\@startsection##1##2{\def\retexodf@level{##2}\retexodf@startsection{##1}{##2}}%
    \let\retexodf@sect\@sect
    \def\@sect##1##2##3##4##5{\@tempskipa##5\relax
      \ifdim\@tempskipa>\z@\retexodf@heading{##2}\fi
      \retexodf@sect{##1}{##2}{##3}{##4}{##5}}%
    \let\retexodf@ssect\@ssect
    \def\@ssect##1##2##3{\@tempskipa##3\relax
      \ifdim\@tempskipa>\z@\retexodf@heading\retexodf@level\fi
      \retexodf@ssect{##1}{##2}{##3}}%
    % (memoir's \@startsection has its own \@sect, KOMA-Script all of
    % its own.)
    \ifdefined\M@sect
      \let\retexodf@msect\M@sect
      \def\M@sect##1##2##3##4##5{\@tempskipa##5\relax
        \ifdim\@tempskipa>\z@\retexodf@heading{##2}\fi
        \retexodf@msect{##1}{##2}{##3}{##4}{##5}}%
    \fi
    \ifdefined\scr@startsection
      \let\retexodf@scrstart\scr@startsection
      \def\scr@startsection##1##2{\def\retexodf@level{\numexpr##2\relax}%
        \retexodf@scrstart{##1}{##2}}%
      \let\retexodf@scrsect\scr@sect
      \def\scr@sect##1##2{\retexodf@scrhead{##2}\retexodf@scrsect{##1}{##2}}%
      \let\retexodf@scrssect\scr@ssect
      \def\scr@ssect{\retexodf@scrhead\retexodf@level\retexodf@scrssect}%
      \def\retexodf@scrhead##1{%
        \expandafter\ifx\csname if@startsection@runin\expandafter\endcsname
          \csname iftrue\endcsname\else\retexodf@heading{##1}\fi}%
    \fi
    \let\retexodf@xsect\@xsect
    \def\@xsect{\directlua{retexodf.heading = nil}\retexodf@xsect}%
  \fi
  \ifdefined\@makefntext
    \let\retexodf@makefntext\@makefntext
    \long\def\@makefntext##1{\directlua{retexodf.note()}\retexodf@b{fn}%
      \retexodf@makefntext{##1}\par\retexodf@e\directlua{retexodf.endnote()}}%
    \let\retexodf@fntextwrapped\@makefntext
    \let\retexodf@makefnmark\@makefnmark
    \def\@makefnmark{\retexodf@b{fnmark}\retexodf@makefnmark\retexodf@e}%
    \let\retexodf@fnmarkwrapped\@makefnmark
  \fi
  \ifdefined\@xfloat
    \let\retexodf@xfloat\@xfloat
    \def\@xfloat##1[##2]{\retexodf@xfloat{##1}[{##2}]\retexodf@k{float}{##1}{BDC}}%
    \let\retexodf@endfloatbox\@endfloatbox
    \def\@endfloatbox{\par\retexodf@e\retexodf@endfloatbox}%
  \fi
  \ifdefined\@makecaption
    \let\retexodf@makecaption\@makecaption
    \long\def\@makecaption##1##2{\retexodf@b{caption}\let\retexodf@anchor\retexodf@anchorlater
      \retexodf@makecaption{\retexodf@capnum##1\retexodf@e}{##2}\retexodf@e
      \ifx\retexodf@pending\@empty\else
        \retexodf@k{anchor}{\retexodf@pending}{DP}\global\let\retexodf@pending\@empty
      \fi}%
  \fi
  \let\retexodf@label\label
  % (Before the text of an item or a theorem: in this text, as an anchor.)
  \def\label##1{\retexodf@k{\ifvmode\if@inlabel anchor\else label\fi\else label\fi}{##1}{DP}\ifmmode\retexodf@eqanchor\fi\retexodf@label{##1}}%
  % (amsmath keeps LaTeX's \label for the labels of its displays; their
  % names may be in braces.)
  \ifdefined\ltx@label
    \let\retexodf@ltxlabel\ltx@label
    \def\ltx@label##1{\retexodf@ltxkey##1\@nil\retexodf@eqanchor\retexodf@ltxlabel{##1}}%
    \def\retexodf@ltxkey##1\@nil{\retexodf@k{label}{##1}{DP}}%
  \fi
  \directlua{if retexodf.text then tex.sprint(luatexbase.registernumber("catcodetable@atletter"),
    string.char(92) .. "retexodf@othernotes") end}%
  % The number of each page as it is printed (retexodf.page).
  \ifdefined\AddToHook
    \AddToHook{shipout/before}{\protected@edef\retexodf@name{\thepage}%
      \directlua{retexodf.page = "\luaescapestring{\detokenize\expandafter{\retexodf@name}}"}}%
  \fi
  % The alternative text of an image (graphicx's key alt), before it; an
  % artifact has none.
  \ifdefined\KV@Gin@alt
    \let\retexodf@ginalt\KV@Gin@alt
    \def\KV@Gin@alt##1{\protected@edef\retexodf@name{%
        \ifcsname text_purify:n\endcsname\csname text_purify:n\expandafter\endcsname
        \else\expandafter\@firstofone\fi{##1}}%
      \retexodf@k{alt}{\retexodf@name}{DP}\retexodf@ginalt{##1}}%
  \fi
  \ifdefined\KV@Gin@artifact
    \let\retexodf@ginartifact\KV@Gin@artifact
    \def\KV@Gin@artifact##1{\retexodf@ginartifact{##1}%
      \lowercase{\ifx\relax##1\relax\else\def\retexodf@name{##1}}\def\@tempa{true}%
        \ifx\retexodf@name\@tempa\retexodf@k{alt}{}{DP}\fi\fi}%
  \fi
  % \url sets its text in mathematics: it is no formula.
  \ifdefined\Url@FormatString
    \let\retexodf@urlformat\Url@FormatString
    \def\Url@FormatString{\let\retexodf@inurl\@empty\directlua{retexodf.url()}\retexodf@urlformat}%
  \fi
  \let\retexodf@ref\ref
  \protected\def\ref{\@ifstar{\retexodf@refs*}{\retexodf@refs{}}}%
  \def\retexodf@refs##1##2{\retexodf@k{ref}{##2}{BDC}\retexodf@ref##1{##2}\retexodf@e}%
  \let\retexodf@pageref\pageref
  \protected\def\pageref{\@ifstar{\retexodf@pagerefs*}{\retexodf@pagerefs{}}}%
  \def\retexodf@pagerefs##1##2{\retexodf@k{pageref}{##2}{BDC}\retexodf@pageref##1{##2}\retexodf@e}%
  \ifdefined\cpageref
    \let\retexodf@cpageref\cpageref
    \let\retexodf@Cpageref\Cpageref
    \let\retexodf@labelcpageref\labelcpageref
    \protected\def\cpageref{\@ifstar{\retexodf@cpagerefs{cpageref}*}{\retexodf@cpagerefs{cpageref}{}}}%
    \protected\def\Cpageref{\@ifstar{\retexodf@cpagerefs{Cpageref}*}{\retexodf@cpagerefs{Cpageref}{}}}%
    \protected\def\labelcpageref{\@ifstar{\retexodf@cpagerefs{labelcpageref}*}{\retexodf@cpagerefs{labelcpageref}{}}}%
    \def\retexodf@cpagerefs##1##2##3{\retexodf@k{pagerefs}{}{BDC}\csname retexodf@##1\endcsname##2{##3}\retexodf@e}%
    \let\retexodf@cpagerange\cpagerefrange
    \let\retexodf@Cpagerange\Cpagerefrange
    \protected\def\cpagerefrange{\@ifstar{\retexodf@cpageranges{cpagerange}*}{\retexodf@cpageranges{cpagerange}{}}}%
    \protected\def\Cpagerefrange{\@ifstar{\retexodf@cpageranges{Cpagerange}*}{\retexodf@cpageranges{Cpagerange}{}}}%
    \def\retexodf@cpageranges##1##2##3##4{\retexodf@k{pagerefs}{}{BDC}\csname retexodf@##1\endcsname##2{##3}{##4}\retexodf@e}%
  \fi
  \@ifpackageloaded{hyperref}{\retexodf@hyperref}{}%
  \ifdefined\contentsline
    \let\retexodf@tocline\contentsline
    \def\contentsline##1{\directlua{retexodf.toc = "\luaescapestring{##1}"}%
      \retexodf@tocline{##1}}%
  \fi
  \@ifpackageloaded{titlesec}{}{\retexodf@parts}%
  \ifdefined\MT@prot@hook
    \let\retexodf@prothook\MT@prot@hook
    \def\MT@prot@hook{\retexodf@prothook\def\retexodf@measure{}}%
  \fi
  \ifdefined\@makechapterhead
    \retexodf@chapter\@makechapterhead
    \retexodf@chapter\@makeschapterhead
  \fi
  \@ifpackageloaded{titlesec}{\retexodf@titlesec}{}}%
% \part and \part* of LaTeX's classes: what \secdef's commands typeset, to
% \@endpart or \@afterheading (\@part itself is patched by languages).
\def\retexodf@parts{%
  \directlua{retexodf.has_parts()}%
  \ifdefined\retexodf@haspart
    \let\retexodf@part@cs\part
    \def\part{\let\secdef\retexodf@partdef\retexodf@part@cs}%
    \ifdefined\@endpart
      \let\retexodf@endpart\@endpart
      \def\@endpart{\directlua{retexodf.ttl_end()}\retexodf@endpart}%
    \else
      \let\retexodf@afterheading\@afterheading
      \def\@afterheading{\directlua{retexodf.ttl_end()}\retexodf@afterheading}%
    \fi
  \fi}%
\let\retexodf@secdef\secdef
\def\retexodf@partdef{\let\secdef\retexodf@secdef\directlua{retexodf.ttl_begin("part")}\secdef}%
% titlesec's headings (it replaces \@sect and the chapter heads): what
% \ttl@select typesets, for each sectioning command, is the heading.
\def\retexodf@titlesec{%
  \ifdefined\ttl@select
    \let\retexodf@ttlselect\ttl@select
    \def\ttl@select##1##2##3##4{%
      \directlua{retexodf.ttl_begin("\luaescapestring{##1}",
        "\ifcsname toclevel@##1\endcsname\csname toclevel@##1\endcsname\fi")}%
      \retexodf@ttlselect{##1}{##2}{##3}{##4}%
      \directlua{retexodf.ttl_end()}}%
  \fi}%
% The anchor of a numbered equation, at its label (hyperref's own is in the
% formula, where \retexodf@anchor leaves it out).
\def\retexodf@eqanchor{\@ifpackageloaded{hyperref}{%
  \ifdefined\@currentHref\ifx\@currentHref\@empty\else
    \retexodf@k{anchor}{\@currentHref}{DP}\fi\fi}{}}%
% hyperref's links that are not \ref's: the entries of the tables of
% contents (\contentsline's fourth argument is the anchor of the heading;
% its title is the link, in its paragraph), \hyperref[label]{text}
% (to a label), and \hyperlink, through which the pages of an index go to
% anchor page.N. Their targets are bookmarks:
% hyperref's anchors (\hyper@anchorstart, \hyper@anchor: headings,
% numbered or not, floats, \hypertarget), outside formulas, and one per
% page at its top (page.\thepage, as hyperref names them).
\def\retexodf@hyperref{%
  \let\retexodf@contentsline\contentsline
  \def\contentsline##1##2##3##4{%
    \if\relax\detokenize{##4}\relax
      \retexodf@contentsline{##1}{##2}{##3}{##4}%
    \else
      \retexodf@contentsline{##1}{\retexodf@k{ref}{##4}{BDC}##2\retexodf@e}{##3}{##4}%
    \fi}%
  \let\retexodf@anchorstart\hyper@anchorstart
  \def\hyper@anchorstart##1{\retexodf@anchor{##1}\retexodf@anchorstart{##1}}%
  \let\retexodf@anchor@\hyper@anchor
  \def\hyper@anchor##1{\retexodf@anchor{##1}\retexodf@anchor@{##1}}%
  \let\retexodf@hyperrefcs\hyperref
  \protected\def\hyperref{\@ifnextchar[\retexodf@hyperrefopt\retexodf@hyperrefcs}%
  \def\retexodf@hyperrefopt[##1]##2{\protected@edef\retexodf@name{##1}%
    \retexodf@hyperrefcs[{##1}]{\retexodf@k{ref}{\retexodf@name}{BDC}##2\retexodf@e}}%
  % Every other internal link (\autoref, \nameref, LaTeX's own \cite,
  % cleveref's and glossaries' links); (link) gives way to the (ref) of a
  % \ref or of one of the above, around it or in it.
  \ifdefined\hyper@link
    \let\retexodf@hyperlink@\hyper@link
    \def\hyper@link##1##2##3{\protected@edef\retexodf@dest{##2}%
      \retexodf@hyperlink@{##1}{##2}{\retexodf@k{link}{\retexodf@dest}{BDC}##3\retexodf@e}}%
  \fi
  \let\retexodf@hyperlink\hyperlink
  \def\hyperlink##1##2{\protected@edef\retexodf@name{##1}%
    \retexodf@hyperlink{##1}{\retexodf@k{ref}{\retexodf@name}{BDC}##2\retexodf@e}}%
  % Citations (natbib's and biblatex's) link with \hyper@natlinkstart
  % and \hyper@natlinkend to the anchor cite.KEY of the entry, which
  % \hyper@natanchorstart puts in the bibliography.
  \ifdefined\hyper@natlinkstart
    \let\retexodf@natlinkstart\hyper@natlinkstart
    \def\hyper@natlinkstart##1{\protected@edef\retexodf@name{cite.##1}%
      \retexodf@k{ref}{\retexodf@name}{BDC}\retexodf@natlinkstart{##1}}%
    \let\retexodf@natlinkend\hyper@natlinkend
    \def\hyper@natlinkend{\retexodf@natlinkend\retexodf@e}%
  \fi
  \ifdefined\AddToHook
    \AddToHook{shipout/background}{%
      \protected@edef\retexodf@page{page.\thepage}\retexodf@k{anchor}{\retexodf@page}{DP}}%
  \fi}%
\def\retexodf@anchor#1{\ifmmode\else
  \protected@edef\retexodf@name{#1}\retexodf@k{anchor}{\retexodf@name}{DP}\fi}%
% In a caption, the anchor waits for its end (in the caption's text, it
% would split the caption from its number).
\def\retexodf@anchorlater#1{\protected@xdef\retexodf@pending{#1}}%
\let\retexodf@pending\@empty
% tabularray builds its tables of boxes (no alignment): its rows and
% cells are marked where they are put, its table once built. The rules
% (hlines above and below the row, vlines left of the first column and
% right of a cell) and the cells' spans are read from its data; the
% cells a cell spans (omitted) are not marked.
\def\retexodf@tblrnum#1{\number\numexpr0#1\relax}%
\def\retexodf@tblri{\csname l__tblr_i_tl\endcsname}%
\def\retexodf@tblrj{\csname l__tblr_j_tl\endcsname}%
\def\retexodf@tblrdata#1{\retexodf@tblrnum{\csname __tblr_data_item:neen\endcsname
  {cell}{\retexodf@tblri}{\retexodf@tblrj}{#1}}}%
\def\retexodf@tblrspec#1#2{\retexodf@tblrnum{\csname __tblr_spec_item:ne\endcsname
  {#1}{[#2]/@#1-count}}}%
\def\retexodf@tblrspan#1{\ifnum\retexodf@tblrdata{#1}>1 \retexodf@tblrdata{#1}\else 1\fi}%
\protected\def\retexodf@tblrrow{\pdfextension literal{/ODF <</R (row) /T
  \retexodf@tblrspec{hline}{\retexodf@tblri}\space/B
  \ifnum\retexodf@tblri=\c@rowcount
    \retexodf@tblrspec{hline}{\the\numexpr\retexodf@tblri+1\relax}\else 0\fi>> BDC}}%
\protected\def\retexodf@tblrcell{\pdfextension literal{/ODF <</R (cell) /S
  \retexodf@tblrspan{colspan}\space/L
  \ifnum\retexodf@tblrj=1 \retexodf@tblrspec{vline}{1}\else 0\fi\space/Rr
  \retexodf@tblrspec{vline}{\the\numexpr\retexodf@tblrj+\retexodf@tblrspan{colspan}\relax}\space
  /T 0 /B 0 /V \retexodf@tblrspan{rowspan} /XL \retexodf@tblrsep{leftsep}\space
  /PL \retexodf@tblrsep{leftsep} /PR \retexodf@tblrsep{rightsep}>> BDC}}%
% The space left or right of a cell's content (its box starts at it), in
% bp.
\def\retexodf@tblrsep#1{\strip@pt\dimexpr(\csname __tblr_data_item:nen\endcsname
  {column}{\retexodf@tblrj}{#1})*7200/7227\relax}%
\def\retexodf@tblr{%
  \expandafter\let\expandafter\retexodf@tblrtable\csname __tblr_build_one_table:nnNN\endcsname
  \expandafter\def\csname __tblr_build_one_table:nnNN\endcsname##1##2##3##4{%
    \retexodf@tblrtable{##1}{##2}##3##4%
    \directlua{retexodf.tblr(\number\csname l__tblr_table_box\endcsname)}}%
  \expandafter\let\expandafter\retexodf@tblrputrow\csname __tblr_put_one_row:n\endcsname
  \expandafter\def\csname __tblr_put_one_row:n\endcsname##1{%
    \retexodf@tblrputrow{\retexodf@tblrrow##1\retexodf@e}}%
  \expandafter\let\expandafter\retexodf@tblrputcell\csname __tblr_put_one_cell:n\endcsname
  \expandafter\def\csname __tblr_put_one_cell:n\endcsname##1{%
    \ifnum\retexodf@tblrdata{omit}>0
      \retexodf@tblrputcell{##1}%
    \else
      \retexodf@tblrputcell{\retexodf@tblrcell##1\retexodf@e}%
    \fi}}%
% longtable's chunks of rows (box 0 after \LT@echunk), the head's and
% foot's among them; its caption, a row of the head.
% (\LT@end@hd@ft is expanded where TeX looks for \noalign: the head's
% and foot's boxes are marked at \LT@get@widths, after it.)
\def\retexodf@longtable{%
  \let\retexodf@ltechunk\LT@echunk
  \def\LT@echunk{\retexodf@ltechunk
    \directlua{retexodf.longtable(\number\c@LT@tables)}}%
  \let\retexodf@ltgetwidths\LT@get@widths
  \def\LT@get@widths{\directlua{retexodf.longtable_parts(\number\LT@firsthead,
    \number\LT@head, \number\LT@foot, \number\LT@lastfoot)}\retexodf@ltgetwidths}%
  \let\retexodf@ltmakecaption\LT@makecaption
  \def\LT@makecaption##1##2##3{\retexodf@ltmakecaption{\retexodf@b{caption}##1}%
    {\retexodf@capnum##2\retexodf@e}{##3\retexodf@e}}}%
% A tabular's box, once built, is marked as a table (LaTeX from
% 2026-06-01 sets tabulars in text, not in mathematics).
\newbox\retexodf@tabbox
\def\retexodf@tabular{\ifhmode
  \setbox\retexodf@tabbox\lastbox
  \directlua{retexodf.tabular(\number\retexodf@tabbox)}\box\retexodf@tabbox\fi}%
\def\retexodf@tabulars{%
  \let\retexodf@endtabular\endtabular
  \def\endtabular{\retexodf@endtabular\retexodf@tabular}%
  \expandafter\let\expandafter\retexodf@endtabulars\csname endtabular*\endcsname
  \expandafter\def\csname endtabular*\endcsname{\retexodf@endtabulars\retexodf@tabular}}%
\def\retexodf@chapter#1{%
  \expandafter\let\csname retexodf@\string#1\endcsname#1%
  \edef#1##1{\noexpand\retexodf@heading\z@\noexpand\directlua{retexodf.keep = true}%
    \expandafter\noexpand\csname retexodf@\string#1\endcsname{##1}%
    \noexpand\directlua{retexodf.keep = nil retexodf.heading = nil}}}%
% With beamer, before the packages' code for the start of the document,
% which can typeset frames (title pages, outlines).
\def\retexodf@begin{\let\retexodf@begin\relax
  \@ifclassloaded{beamer}{\retexodf@beamer}{%
    \ifdefined\AddToHook\AddToHook{begindocument/end}{\retexodf@latex}\else\retexodf@latex\fi}%
  \retexodf@tabulars
  \ifdefined\LT@echunk\ifdefined\LT@makecaption\retexodf@longtable\fi\fi
  \ifdefined\pgfsys@beginpicture\retexodf@pgf\fi
  \directlua{if retexodf.text then tex.sprint(luatexbase.registernumber("catcodetable@atletter"),
    string.char(92) .. "retexodf@textdoc") end}%
  \ifcsname __tblr_put_one_cell:n\endcsname
    \ifcsname __tblr_put_one_row:n\endcsname
      \ifcsname __tblr_build_one_table:nnNN\endcsname
        \ifcsname l__tblr_table_box\endcsname\retexodf@tblr\fi
      \fi
    \fi
  \fi}%
\ifdefined\AddToHook
  \AddToHook{begindocument/before}{\@ifclassloaded{beamer}{\retexodf@begin}{}}%
\fi
\AtBeginDocument{\retexodf@begin}%
]]
local lines = {}
for l in tex_code:gmatch("[^\n]+") do
  lines[#lines + 1] = l
end
tex.print(luatexbase.registernumber("catcodetable@atletter"), lines)
