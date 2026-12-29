//! Colours, opacity and changed tables of OpenType fonts: the callbacks of
//! luaotfload. The expected values are what lualatex (TeX Live 2025) gives
//! for the same documents.

use std::path::PathBuf;
use std::process::Command;

/// Runs `doc` as `t.tex` in a directory of its own; returns the lines of
/// the file `out.txt` it writes and the directory.
fn run(name: &str, doc: &str) -> (Vec<String>, PathBuf) {
    let dir = std::env::temp_dir().join(format!("retex-fontcb-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("t.tex"), doc).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_retex"))
        .args(["-interaction=nonstopmode", "t.tex"])
        .env("RETEX_CACHE", dir.join("cache"))
        .current_dir(&dir)
        .output()
        .unwrap();
    let text = std::fs::read_to_string(dir.join("out.txt")).unwrap_or_else(|_| {
        panic!("{}", String::from_utf8_lossy(&out.stderr));
    });
    (text.lines().map(str::to_owned).collect(), dir)
}

/// The opacity of fontspec's `Color` (eight digits) and `Opacity`: a colour
/// stack of its own, with the graphics states in the page's resources
/// (#125).
#[test]
fn opacity_of_fonts() {
    let doc = r#"\documentclass{article}
\usepackage{fontspec}
\newfontfamily\A{lmroman10-regular.otf}[Color=FF000080]
\newfontfamily\B{lmroman10-regular.otf}[Opacity=0.5]
\newfontfamily\C{lmroman10-regular.otf}[Color=0000FFFF]
\begin{document}
\pdfvariable compresslevel=0 \pdfvariable objcompresslevel=0
\setbox0\hbox{\A b\B c\C d}
\directlua{
local out = io.open("out.txt", "w")
local whatsit, glyph = node.id("whatsit"), node.id("glyph")
local names = {}
for n in node.traverse(tex.box[0].list) do
  if n.id == whatsit and n.subtype == node.subtype("pdf_colorstack") then
    names[n.stack] = names[n.stack] or (n.stack == 0 and "color" or "opacity")
    out:write(names[n.stack], " ", n.command, " ", n.data or "", string.char(10))
  elseif n.id == glyph then
    out:write(string.char(n.char), string.char(10))
  end
end
out:close()}
\box0
\end{document}
"#;
    let (lines, dir) = run("opacity", doc);
    assert_eq!(
        lines,
        [
            "color 1 1 0 0 rg",
            "opacity 1 /TransGs0.502 gs",
            "b",
            "color 0 0 0 0 rg",
            "opacity 0 /TransGs0.498 gs",
            "c",
            "color 0 0 0 1 rg",
            "opacity 2 ",
            "d",
            "color 2 ",
        ]
    );
    let pdf = std::fs::read(dir.join("t.pdf")).unwrap();
    let pdf = String::from_utf8_lossy(&pdf);
    for state in ["/TransGs0.502<</ca 0.502>>", "/TransGs0.498<</ca 0.498>>"] {
        assert!(pdf.contains(state), "no {state}");
    }
    assert!(pdf.contains("/TransGs0.502 gs"));
    let _ = std::fs::remove_dir_all(&dir);
}

/// `luaotfload.patch_font` and `patch_font_unsafe` can change the widths,
/// the kerns, the italic corrections and the text of a font (#125).
#[test]
fn patch_font_changes_a_font() {
    let doc = r##"\documentclass{article}
\directlua{
lines = {}
function say(...)
  local r = {...}
  for i, v in ipairs(r) do r[i] = tostring(v) end
  table.insert(lines, table.concat(r, " "))
end
local function change(kind) return function(f, name, id)
  if type(f) == "number" then return say(kind, "number", f, id) end
  if not name:find("probe") then return end
  say(kind, name, type(id), f.psname, f.characters[102].tounicode)
  f.characters[102].width = 10 * 65536
  f.characters[102].tounicode = "0058"
  f.characters[103].kerns = { [104] = 3 * 65536 }
  f.characters[103].italic = 2 * 65536
end end
luatexbase.add_to_callback("luaotfload.patch_font", change("safe"), "probe")
luatexbase.add_to_callback("luaotfload.patch_font_unsafe", change("unsafe"), "probe")
}
\begin{document}
\font\node="file:lmroman10-regular.otf:mode=node;+probe"
\font\base="file:lmroman10-regular.otf:mode=base;+probe"
\font\again="file:lmroman10-regular.otf:mode=node;+probe"
\font\other="file:lmroman10-regular.otf:mode=node"
\def\measure#1#2{\setbox0\hbox{#1f}\setbox1\hbox{#1g\/}\setbox2\hbox{#1gh}%
  \directlua{say("#2", tex.box[0].width, tex.box[1].width, tex.box[2].width)}}
\measure\node{node} \measure\base{base} \measure\again{again} \measure\other{other}
\node f \directlua{say(font.getfont(font.current()).characters[102].tounicode)
local out = io.open("out.txt", "w")
out:write(table.concat(lines, string.char(10)))
out:close()}
\end{document}
"##;
    let (lines, dir) = run("patch", doc);
    assert_eq!(
        lines,
        [
            "safe file:lmroman10-regular.otf:mode=node;+probe number LMRoman10-Regular 0066",
            "safe file:lmroman10-regular.otf:mode=base;+probe number LMRoman10-Regular 0066",
            "unsafe number 16 18",
            "node 655360 458752 888668",
            "base 655360 458752 888668",
            "again 655360 458752 888668",
            "other 200540 327680 692060",
            "0058",
        ]
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// The same callback on a mathematics font: a character's italic
/// correction and the constants of the MATH table.
#[test]
fn patch_font_changes_a_math_font() {
    let doc = r#"\documentclass{article}
\usepackage{unicode-math}
\directlua{
luatexbase.add_to_callback("luaotfload.patch_font", function(f)
  if f.MathConstants and f.characters[0x1D453] then
    f.characters[0x1D453].italic = 5 * 65536
    f.MathConstants.SuperscriptShiftUp = 9 * 65536
    f.MathConstants.SuperscriptShiftUpCramped = 9 * 65536
  end
end, "probe")}
\setmathfont{latinmodern-math.otf}
\begin{document}
\setbox0=\hbox{$f^2$}\setbox1=\hbox{$f$}
\directlua{
local out = io.open("out.txt", "w")
out:write(tex.box[0].width, " ", tex.box[0].height, " ", tex.box[1].width, string.char(10))
out:close()}
\end{document}
"#;
    let (lines, dir) = run("patch-math", doc);
    assert_eq!(lines, ["946536 894435 321126"]);
    let _ = std::fs::remove_dir_all(&dir);
}
