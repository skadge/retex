-- retex-odf.lua: loaded by retex before the document for
-- --output-format=odp. It marks the document's structure in the PDF with
-- marked content of tag /ODF, which the conversion to OpenDocument reads:
--
--   paragraphs   /ODF <</R (p) /W hsize /A (j|l|r|c) /D listdepth
--                  /M totalleftmargin /I parindent /B baselineskip
--                  /E (environment)>> BDC
--                at the start of the first line's box and EMC at the end
--                of the last line's box, both at their positions (the
--                literals move the origin to the current point);
--   mathematics  R (math): inline, only characters (kept as text);
--                (mathc): inline, built (fractions, roots, stacked
--                scripts); (mathd): displayed;
--   beamer       R (title) around the frame title; (header), (footer),
--                (sidebar), (navigation), (background) around the
--                theme's parts; on title pages, (doctitle), (subtitle),
--                (author), (institute), (date) around their texts;
--   pictures     R (picture) around pgf (TikZ) pictures;
--   lists        R (label) around the labels of list items;
--   pages        /ODF <</Frame n /Slide k /Part p>> DP: the number of
--                beamer's frame (counted by this code), the slide in it,
--                and the page of a frame with frame breaks;
--   notes        /ODF <</R (note) /T <UTF-8 text>>> DP: the text of
--                beamer's notes of a slide.

retexodf = retexodf or {}

local bp = 72 / 72.27 / 65536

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

luatexbase.add_to_callback("post_linebreak_filter", function(head)
  local first, last
  for n in node.traverse_id(HLIST, head) do
    first = first or n
    last = n
  end
  if not first then
    return true
  end
  local env = token.get_macro("@currenvir") or ""
  local props = string.format(
    "/ODF <</R (p) /W %s /A (%s) /D %d /M %s /I %s /B %s /E (%s)>> BDC",
    num(tex.hsize), alignment(), count("@listdepth") or 0,
    num(dimen("@totalleftmargin")), num(tex.parindent),
    num(tex.baselineskip and tex.baselineskip.width), env:gsub("[()\\]", ""))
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

local WHATSIT = node.id("whatsit")
local LITERAL = node.subtype("pdf_literal")

-- Whether a list holds paragraphs (beamer's columns are vertically
-- centred in mathematics: not a formula).
local function holds_paragraphs(h)
  for n in node.traverse(h) do
    if n.id == WHATSIT and n.subtype == LITERAL and n.data
        and n.data:find("/ODF <</R (p)", 1, true) then
      return true
    end
    if (n.id == HLIST or n.id == VLIST) and n.head and holds_paragraphs(n.head) then
      return true
    end
  end
  return false
end

luatexbase.add_to_callback("post_mlist_to_hlist_filter", function(head, display)
  if not head or holds_paragraphs(head) then
    return head
  end
  local role = display == "display" and "mathd" or (built(head) and "mathc" or "math")
  head = node.insert_before(head, head, literal("/ODF <</R (" .. role .. ")>> BDC"))
  node.insert_after(head, node.tail(head), literal("EMC"))
  return head
end, "retexodf.math")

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

luatexbase.add_to_callback("pre_shipout_filter", function(box)
  if box.head then
    number_lists(box.head, { n = 0 })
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
local GLUE = node.id("glue")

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

local tex_code = [[
\protected\def\retexodf@b#1{\pdfextension literal{/ODF <</R (#1)>> BDC}}%
\protected\def\retexodf@e{\pdfextension literal{EMC}}%
\def\retexodf@part#1#2{\addtobeamertemplate{#1}{\retexodf@b{#2}}{\retexodf@e}}%
\def\retexodf@wrap#1#2{%
  \ifx#1\@empty\else
    \expandafter\let\csname retexodf@#2\endcsname#1%
    \edef#1{\noexpand\leavevmode\noexpand\retexodf@b{#2}\expandafter\noexpand\csname retexodf@#2\endcsname
      \noexpand\retexodf@e}%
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
  \def\pgfsys@beginpicture{\retexodf@b{picture}\retexodf@bp}%
  \def\pgfsys@endpicture{\retexodf@ep\retexodf@e}}%
\let\retexodf@item\@item
\def\@item[#1]{\retexodf@item[{\retexodf@b{label}#1\retexodf@e}]}%
\AtBeginDocument{%
  \@ifclassloaded{beamer}{\retexodf@beamer}{}%
  \ifdefined\pgfsys@beginpicture\retexodf@pgf\fi}%
]]
local lines = {}
for l in tex_code:gmatch("[^\n]+") do
  lines[#lines + 1] = l
end
tex.print(luatexbase.registernumber("catcodetable@atletter"), lines)
