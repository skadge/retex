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
