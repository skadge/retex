-- retex-odp.lua: loaded by retex before the document for
-- --output-format=odp. It marks the document's structure in the PDF with
-- marked content of tag /ODP, which the conversion to ODP reads:
--
--   paragraphs   /ODP <</R (p) /W hsize /A (j|l|r|c) /D listdepth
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
--   pages        /ODP <</Frame n /Slide k>> DP: beamer's frame number
--                and the slide in the frame.

retexodp = retexodp or {}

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
    "/ODP <</R (p) /W %s /A (%s) /D %d /M %s /I %s /B %s /E (%s)>> BDC",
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
end, "retexodp.paragraphs")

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
        and n.data:find("/ODP <</R (p)", 1, true) then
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
  head = node.insert_before(head, head, literal("/ODP <</R (" .. role .. ")>> BDC"))
  node.insert_after(head, node.tail(head), literal("EMC"))
  return head
end, "retexodp.math")

luatexbase.add_to_callback("pre_shipout_filter", function(box)
  local frame = count("c@framenumber")
  local slide = count("beamer@slideinframe")
  if frame and slide then
    local p = literal(string.format("/ODP <</Frame %d /Slide %d>> DP", frame, slide))
    if box.head then
      box.head = node.insert_before(box.head, box.head, p)
    else
      box.head = p
    end
  end
  return true
end, "retexodp.pages")

local tex_code = [[
\protected\def\retexodp@b#1{\pdfextension literal{/ODP <</R (#1)>> BDC}}%
\protected\def\retexodp@e{\pdfextension literal{EMC}}%
\def\retexodp@part#1#2{\addtobeamertemplate{#1}{\retexodp@b{#2}}{\retexodp@e}}%
\def\retexodp@wrap#1#2{%
  \ifx#1\@empty\else
    \expandafter\let\csname retexodp@#2\endcsname#1%
    \edef#1{\noexpand\leavevmode\noexpand\retexodp@b{#2}\expandafter\noexpand\csname retexodp@#2\endcsname
      \noexpand\retexodp@e}%
  \fi}%
\def\retexodp@titlepage{%
  \begingroup
  \retexodp@wrap\inserttitle{doctitle}%
  \retexodp@wrap\insertsubtitle{subtitle}%
  \retexodp@wrap\insertauthor{author}%
  \retexodp@wrap\insertinstitute{institute}%
  \retexodp@wrap\insertdate{date}}%
\def\retexodp@beamer{%
  \retexodp@part{frametitle}{title}%
  \retexodp@part{headline}{header}%
  \retexodp@part{footline}{footer}%
  \retexodp@part{sidebar left}{sidebar}%
  \retexodp@part{sidebar right}{sidebar}%
  \retexodp@part{navigation symbols}{navigation}%
  \retexodp@part{background canvas}{background}%
  \retexodp@part{background}{background}%
  \addtobeamertemplate{title page}{\retexodp@titlepage}{\endgroup}}%
\def\retexodp@pgf{%
  \let\retexodp@bp\pgfsys@beginpicture
  \let\retexodp@ep\pgfsys@endpicture
  \def\pgfsys@beginpicture{\retexodp@b{picture}\retexodp@bp}%
  \def\pgfsys@endpicture{\retexodp@ep\retexodp@e}}%
\let\retexodp@item\@item
\def\@item[#1]{\retexodp@item[{\retexodp@b{label}#1\retexodp@e}]}%
\AtBeginDocument{%
  \@ifclassloaded{beamer}{\retexodp@beamer}{}%
  \ifdefined\pgfsys@beginpicture\retexodp@pgf\fi}%
]]
local lines = {}
for l in tex_code:gmatch("[^\n]+") do
  lines[#lines + 1] = l
end
tex.print(luatexbase.registernumber("catcodetable@atletter"), lines)
