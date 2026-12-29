//! Callbacks that act on the PDF output, and the MATH data of the Lua font
//! tables. The expected values are what LuaTeX 1.17 gives for the same
//! documents.

use std::path::PathBuf;
use std::process::Command;

/// Runs `doc` as `t.tex` with `args` in a directory of its own; returns the
/// lines of the file `out.txt` it writes and the directory.
fn run(name: &str, args: &[&str], doc: &str) -> (Vec<String>, PathBuf) {
    let dir = std::env::temp_dir().join(format!("retex-callbacks-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("t.tex"), doc).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_retex"))
        .args(args)
        .args(["-interaction=nonstopmode", "t.tex"])
        .env("RETEX_CACHE", dir.join("cache"))
        .current_dir(&dir)
        .output()
        .unwrap();
    let text = std::fs::read_to_string(dir.join("out.txt")).unwrap_or_else(|_| {
        panic!("{}", String::from_utf8_lossy(&out.stdout));
    });
    (text.lines().map(str::to_owned).collect(), dir)
}

/// `process_rule` draws user rules, which draw nothing without it, and
/// `finish_pdfpage` can still set the attributes of the page.
#[test]
fn process_rule_and_finish_pdfpage() {
    let doc = r#"\catcode`\{=1 \catcode`\}=2
\directlua{tex.enableprimitives("", tex.extraprimitives())
out = io.open("out.txt", "w")
function say(...)
  local r = {...}
  for i, v in ipairs(r) do r[i] = tostring(v) end
  out:write(table.concat(r, " "), string.char(10))
end
callback.register("process_rule", function(r, w, h)
  say("rule", r.subtype, w, h)
  pdf.print("0 0 7 7 re f")
end)
callback.register("finish_pdfpage", function(shipping)
  say("page", shipping, tex.count[0])
  pdf.setpageattributes("/Probe " .. tex.count[0])
end)
function rule(sub, w, h, d)
  local r = node.new("rule", sub)
  r.width = w * 65536 r.height = h * 65536 r.depth = d * 65536
  return r
end
}
\outputmode=1 \pdfvariable compresslevel=0 \pdfvariable objcompresslevel=0
\pagewidth=100pt \pageheight=100pt
\count0=1
\directlua{
local a, b, c = rule(4, 5, 2, 1), rule(0, 3, 2, 0), rule(4, 0, 2, 1)
a.next = b b.next = c
tex.box[1] = node.hpack(a)
}
\shipout\box1
\count0=2
\directlua{callback.register("process_rule", nil) tex.box[1] = node.hpack(rule(4, 5, 2, 1))}
\saveboxresource1
\shipout\hbox{\useboxresource\lastsavedboxresourceindex}
\directlua{out:close()}
\end
"#;
    let (lines, dir) = run("pdf", &["-ini"], doc);
    assert_eq!(
        lines,
        [
            "rule 4 327680 196608",
            "page true 1",
            "page true 2",
            "page false 2"
        ]
    );
    let pdf = std::fs::read(dir.join("t.pdf")).unwrap();
    let pdf = String::from_utf8_lossy(&pdf);
    assert_eq!(pdf.matches("0 0 7 7 re f").count(), 1);
    // The ordinary rule is the only one drawn by retex.
    assert_eq!(pdf.matches(" re f").count(), 2, "{pdf}");
    assert!(pdf.contains("/Probe 1") && pdf.contains("/Probe 2"));
    let _ = std::fs::remove_dir_all(&dir);
}

/// The MATH fields of `font.getfont` and `font.getcopy` for Latin Modern
/// Math, at the size luaotfload gives a 10pt font (#111).
#[test]
fn math_fields_of_opentype_fonts() {
    let doc = r#"\documentclass{article}
\usepackage{unicode-math}
\begin{document}
$x$
\directlua{
local out = io.open("out.txt", "w")
local function f(x)
  return x and (math.type(x) == "integer" and tostring(x) or string.format("\csstring\%.1f", x)) or "nil"
end
for i = 1, font.max() do
  local t = font.getfont(i)
  if t and t.MathConstants and t.size > 655000 then
    for _, t in ipairs({t, font.getcopy(i)}) do
      local a, c = t.characters[0x1D465], 0x28
      while t.characters[c].next do c = t.characters[c].next end
      local v = t.characters[c].vert_variants
      out:write(f(a.top_accent), string.char(10))
      for _, p in ipairs(v) do
        out:write(table.concat({f(p.start), f(p["end"]), f(p.advance), f(p.extender)}, " "),
          string.char(10))
      end
    end
    break
  end
end
out:close()}
\end{document}
"#;
    let (lines, dir) = run("math", &[], doc);
    assert_eq!(
        lines,
        [
            // font.getfont: unrounded, `extender` for the extender only.
            "215614.1",
            "0 163185.1 979766.2 nil",
            "326370.3 326370.3 326370.3 1",
            "163185.1 0 979766.2 nil",
            // font.getcopy.
            "215614",
            "0 163185 979766 0",
            "326370 326370 326370 1",
            "163185 0 979766 0",
        ]
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// luaotfload's `resources` and `shared.rawdata` are one table for the
/// node-mode fonts of a file, and the characters are each font's own.
/// The values are lualatex's.
#[test]
fn font_tables_of_a_file() {
    let doc = r#"\documentclass{article}
\font\fa="[lmroman10-regular.otf]:mode=node;script=latn" at 10pt
\font\fb="[lmroman10-regular.otf]:mode=node;script=latn;+smcp" at 12pt
\font\fc="[lmroman10-bold.otf]:mode=node;script=latn" at 10pt
\begin{document}
\fa a\fb a\fc a
\directlua{
local out = io.open("out.txt", "w")
local a = font.getfont(font.id("fa"))
for _, n in ipairs{"fb", "fc"} do
  local f = font.getfont(font.id(n))
  local r, s = a.shared.rawdata, f.shared.rawdata
  out:write(table.concat({n, tostring(f.resources == a.resources),
    tostring(s.resources == f.resources), tostring(s == r),
    tostring(s.descriptions == r.descriptions),
    tostring(s.metadata == r.metadata),
    tostring(f.characters == a.characters), s.metadata.fontname,
    s.descriptions[65].width}, " "), string.char(10))
end
out:close()}
\end{document}
"#;
    let (lines, dir) = run("shared", &[], doc);
    assert_eq!(
        lines,
        [
            "fb true true true true true false LMRoman10-Regular 750",
            "fc false true false false false false LMRoman10-Bold 869",
        ]
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// `page_order_index` orders the pages and `find_output_file` names the PDF
/// (#114). Expected: LuaHBTeX 1.24.
#[test]
fn output_callbacks() {
    let doc = r#"\catcode`\{=1 \catcode`\}=2
\directlua{tex.enableprimitives("", tex.extraprimitives())
out = io.open("out.txt", "w")
local function say(...) out:write(table.concat({...}, " "), string.char(10)) end
callback.register("page_order_index", function(n) say("order", n) return 4 - n end)
callback.register("find_output_file", function(n) say("output", n) return "other.pdf" end)}
\outputmode=1 \pdfvariable compresslevel=0 \pdfvariable objcompresslevel=0
\pagewidth=100pt \pageheight=100pt
\shipout\hbox{\pdfextension literal{1 0 0 1 1 1 cm}}
\shipout\hbox{\pdfextension literal{1 0 0 1 2 2 cm}}
\shipout\hbox{\pdfextension literal{1 0 0 1 3 3 cm}}
\directlua{out:flush()}
\end
"#;
    let (lines, dir) = run("order", &["-ini"], doc);
    assert_eq!(lines, ["output t.pdf", "order 1", "order 2", "order 3"]);
    assert!(!dir.join("t.pdf").exists());
    let pdf = std::fs::read(dir.join("other.pdf")).unwrap();
    let pdf = String::from_utf8_lossy(&pdf);
    // The page tree's nodes in reverse order: three of one page each.
    let kids = |s: &str| -> Vec<u32> {
        let list = s
            .split("/Kids [")
            .nth(1)
            .unwrap()
            .split(']')
            .next()
            .unwrap();
        list.split_whitespace()
            .filter_map(|w| w.parse().ok())
            .filter(|&n| n > 0)
            .collect()
    };
    let root = pdf.split("/Count 3").nth(1).unwrap();
    let nodes = kids(root);
    assert_eq!(nodes.len(), 3);
    assert!(nodes[0] > nodes[1] && nodes[1] > nodes[2], "{nodes:?}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// The text that error callbacks get and what they replace, as LuaHBTeX
/// 1.24 shows them (#114).
#[test]
fn error_and_warning_callbacks() {
    let doc = r#"\catcode`\{=1 \catcode`\}=2
\directlua{tex.enableprimitives("", tex.extraprimitives())
out = io.open("out.txt", "w")
local function say(...) out:write(table.concat({...}, " "), string.char(10)) end
callback.register("show_error_hook", function()
  say((status.lasterrorcontext:gsub(string.char(10) .. " *", "|"))) end)
callback.register("show_warning_message", function()
  say(status.lastwarningtag, status.lastwarningstring) end)}
\undefined \relax
\outputmode=1
\shipout\hbox{\pdfextension dest name{x}fit \pdfextension dest name{x}fit }
\directlua{out:flush()}
\end
"#;
    let (lines, dir) = run("errors", &["-ini"], doc);
    assert_eq!(
        lines,
        [
            r"|l.9 \undefined|\relax",
            "pdf backend ignoring duplicate destination with the name 'x'",
        ]
    );
    let log = std::fs::read_to_string(dir.join("t.log")).unwrap();
    assert!(log.contains("! Undefined control sequence\n"), "{log}");
    assert!(!log.contains("duplicate destination"), "{log}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// `ligatures`, `unicode` and `tounicode` in the tables of a font in base
/// mode, as LuaHBTeX 1.24 gives them (#115).
#[test]
fn ligatures_of_base_mode_fonts() {
    let doc = r#"\documentclass{article}
\begin{document}
\font\x="[lmroman10-regular.otf]:mode=base;script=latn;language=dflt;+tlig;" at 10pt \x
\directlua{
local out = io.open("out.txt", "w")
for _, get in ipairs{font.getfont, font.getcopy} do
  local t = get(font.current()).characters
  for _, p in ipairs{{102, 102}, {102, 105}, {64256, 105}, {45, 45}, {8211, 45}} do
    local l = t[p[1]].ligatures[p[2]]
    out:write(l.char, " ", tostring(l.type), ";")
  end
  out:write(t[64259].tounicode, " ", t[39].tounicode, string.char(10))
end
local u = font.getfont(font.current()).characters
out:write(table.concat(u[64259].unicode, " "), " ", u[39].unicode, string.char(10))
out:close()}
\end{document}
"#;
    let (lines, dir) = run("ligatures", &[], doc);
    assert_eq!(
        lines,
        [
            "64256 nil;64257 nil;64259 nil;8211 nil;8212 nil;006600660069 2019",
            "64256 0;64257 0;64259 0;8211 0;8212 0;006600660069 2019",
            "102 102 105 8217",
        ]
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// The directions of an alignment's rows and cells (`\textdir` for an
/// `\halign`, `\bodydir` for a `\valign`, as outside the cells), and the
/// arguments of the list callbacks for them (#127).
#[test]
fn directions_of_alignments() {
    let doc = r##"\catcode`\{=1 \catcode`\}=2 \catcode`\#=6 \catcode`\&=4 \catcode`\$=3
\directlua{tex.enableprimitives("", tex.extraprimitives())
out = io.open("out.txt", "w")
function list(h)
  local s = ""
  while h do
    local t = node.type(h.id)
    if t == "hlist" or t == "vlist" then
      s = s .. " " .. t:sub(1, 1) .. h.dir .. "(" .. list(h.head) .. ")"
    end
    h = h.next
  end
  return s
end
function box() out:write(list(tex.box[0]), string.char(10)) end
function log(h, group, ...)
  if group == "align_set" or group == "fin_row" or group == "preamble" then
    local t = {...}
    out:write(group)
    for i = 1, select("\string#", ...) do out:write(" ", tostring(t[i])) end
    out:write(string.char(10))
  end
  return true
end
}
\def\show#1{\setbox0#1\directlua{box()}}
\def\table{\halign{##&##\cr\hbox{}&\hbox{}\cr\hbox{}\span\hbox{}\cr}}
\show{\vbox{\table}}
\show{\vbox dir TRT{\table}}
\show{\vbox{\bodydir TRT\table}}
\show{\vbox{\textdir TRT\table}}
\show{\vbox{\halign{\textdir TRT#&#\cr\hbox{}&\hbox{}\cr}}}
\show{\hbox{\textdir TRT\valign{#\cr\hbox{}\cr}}}
\show{\hbox{\bodydir TRT\valign{#\cr\hbox{}\cr}}}
\maxdepth=4sp
\directlua{callback.register("hpack_filter", log) callback.register("vpack_filter", log)}
\show{\vbox dir TRT{\halign to 5sp{#\cr\hbox{}\cr}}}
\show{\hbox dir TRT{\valign to 5sp{#\cr\hbox{}\cr}}}
\directlua{out:close()}
\end
"##;
    let (lines, dir) = run("align-dirs", &["-ini"], doc);
    let table = |out: &str, dir: &str| {
        let cell = format!(" h{dir}( h{dir}())");
        format!(" v{out}( h{dir}({cell}{cell}) h{dir}( h{dir}( h{dir}() h{dir}()) h{dir}()))")
    };
    assert_eq!(
        lines,
        [
            table("TLT", "TLT"),
            table("TRT", "TRT"),
            table("TLT", "TLT"),
            table("TLT", "TRT"),
            " vTLT( hTLT( hTLT( hTRT()) hTLT( hTLT())))".to_owned(),
            " hTLT( vTLT( vTLT( hTLT())))".to_owned(),
            " hTLT( vTRT( vTRT( hTRT())))".to_owned(),
            "align_set 0 additional nil nil".to_owned(),
            "fin_row 0 additional nil nil".to_owned(),
            " vTRT( hTRT( hTRT( hTRT())))".to_owned(),
            "align_set 0 additional 0 nil nil".to_owned(),
            "fin_row 0 additional 4 nil nil".to_owned(),
            "preamble 5 exactly 4 nil nil".to_owned(),
            " hTRT( vTRT( vTRT( hTRT())))".to_owned(),
        ]
    );
    let _ = std::fs::remove_dir_all(dir);
}
