//! Native luaotfload compared with lualatex.
//!
//! `tests/data/otf-cases.tex` lists boxes to typeset in
//! `[lmroman10-regular]:+tlig;` at 10pt and Linux Libertine (regular and
//! bold, as fontspec requests them). `otf-ini.tex` runs them with
//! `retex -ini`; `otf-latex.tex` ran them with lualatex (TeX Live 2025,
//! luaotfload 3.29) to produce `otf-cases.expected`. `otf-dump.lua` writes
//! each box as one line. The tests are skipped when a font is not
//! installed.

mod common;
use common::data;

use std::path::Path;
use std::process::Command;

fn have_font(name: &str) -> bool {
    Command::new("kpsewhich")
        .arg(name)
        .output()
        .map(|o| o.status.success() && !o.stdout.is_empty())
        .unwrap_or(false)
}

/// Runs `retex -ini` on `tests/data/<driver>.tex` (with the other `otf-*`
/// files next to it) and returns the file `<driver>.<ext>` it writes.
fn run(driver: &str, ext: &str) -> String {
    let dir = std::env::temp_dir().join(format!("retex-otf-{}-{driver}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    for f in std::fs::read_dir(data("")).unwrap().flatten() {
        let n = f.file_name();
        if n.to_string_lossy().starts_with("otf-") {
            std::fs::copy(f.path(), dir.join(&n)).unwrap();
        }
    }
    let out = Command::new(env!("CARGO_BIN_EXE_retex"))
        .args(["-ini", "-interaction=nonstopmode", &format!("{driver}.tex")])
        .current_dir(&dir)
        .output()
        .unwrap();
    let res = std::fs::read_to_string(dir.join(format!("{driver}.{ext}")))
        .unwrap_or_else(|_| panic!("no output:\n{}", String::from_utf8_lossy(&out.stdout)));
    let _ = std::fs::remove_dir_all(&dir);
    res
}

fn compare(got: &str, expected: &str) {
    for (i, (g, x)) in got.lines().zip(expected.lines()).enumerate() {
        assert_eq!(g, x, "line {}", i + 1);
    }
    assert_eq!(got.lines().count(), expected.lines().count());
}

#[test]
fn shaping_with_discretionaries() {
    for f in [
        "lmroman10-regular.otf",
        "LinLibertine_R.otf",
        "LinLibertine_RB.otf",
    ] {
        if !have_font(f) {
            eprintln!("{f} not installed; skipped");
            return;
        }
    }
    let expected = std::fs::read_to_string(data("otf-cases.expected")).unwrap();
    compare(&run("otf-ini", "shaped"), &expected);
}

/// `luaotfload.aux` queries (`otf-aux.lua`) on Linux Libertine, Latin
/// Modern, Libertinus Math and a TFM font, compared with lualatex
/// (`otf-aux-latex.tex` produced `otf-aux.expected`).
#[test]
fn aux_functions() {
    for f in [
        "LinLibertine_R.otf",
        "lmroman10-regular.otf",
        "LibertinusMath-Regular.otf",
    ] {
        if !have_font(f) {
            eprintln!("{f} not installed; skipped");
            return;
        }
    }
    let expected = std::fs::read_to_string(data("otf-aux.expected")).unwrap();
    compare(&run("otf-aux-ini", "auxout"), &expected);
}

/// Font ids of repeated `at` and `scaled` requests, compared with lualatex
/// (`otf-ids-latex.tex` produced `otf-ids.expected`).
#[test]
fn font_ids_of_repeated_requests() {
    if !have_font("lmroman7-regular.otf") {
        eprintln!("lmroman7-regular.otf not installed; skipped");
        return;
    }
    let expected = std::fs::read_to_string(data("otf-ids.expected")).unwrap();
    compare(&run("otf-ids-ini", "ids"), &expected);
}

#[test]
#[cfg(unix)] // fontconfig
fn fonts_in_the_fontconfig_directories() {
    // luaotfload indexes the font directories of fontconfig's
    // configuration, among them ~/.fonts and $XDG_DATA_HOME/fonts
    // (observed with an isolated cache and HOME).
    let conf = std::fs::read_to_string("/etc/fonts/fonts.conf").unwrap_or_default();
    if !conf.contains("<dir>~/.fonts</dir>") || !conf.contains("<dir prefix=\"xdg\">fonts</dir>") {
        eprintln!("no ~/.fonts in /etc/fonts/fonts.conf; skipping");
        return;
    }
    let lm = Command::new("kpsewhich")
        .arg("lmroman10-regular.otf")
        .output()
        .unwrap();
    let lm = String::from_utf8_lossy(&lm.stdout).trim().to_owned();
    if lm.is_empty() {
        return;
    }
    let dir = std::env::temp_dir().join(format!("retex-otf-{}-fontconfig", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    for d in ["home/.fonts", "xdg/fonts", "job"] {
        std::fs::create_dir_all(dir.join(d)).unwrap();
    }
    std::fs::copy(&lm, dir.join("home/.fonts/retex-home-font.otf")).unwrap();
    std::fs::copy(&lm, dir.join("xdg/fonts/retex-xdg-font.otf")).unwrap();
    std::fs::write(
        dir.join("job/f.tex"),
        r"\catcode`\{=1 \catcode`\}=2
\directlua{
  require('luaotfload-main')
  callback.register('define_font', luaotfload.define_font)
}
\font\a={file:retex-home-font.otf} \font\b={file:retex-xdg-font.otf}
\end
",
    )
    .unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_retex"))
        .args(["-ini", "-interaction=nonstopmode", "f.tex"])
        .env("HOME", dir.join("home"))
        .env("XDG_DATA_HOME", dir.join("xdg"))
        .current_dir(dir.join("job"))
        .output()
        .unwrap();
    let log = std::fs::read_to_string(dir.join("job/f.log")).unwrap_or_default();
    assert!(out.status.success(), "{log}");
    assert!(!log.contains("not loadable"), "{log}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn delimiter_variants_before_assemblies() {
    if !have_font("texgyrepagella-math.otf") {
        eprintln!("texgyrepagella-math.otf not installed; skipped");
        return;
    }
    let expected = std::fs::read_to_string(data("otf-delims.expected")).unwrap();
    compare(&run("otf-delims-ini", "dl"), &expected);
}

/// Accents over wide nuclei take the font's horizontal assembly once its
/// variants are too narrow, compared with lualatex (`otf-accents-latex.tex`
/// produced `otf-accents.expected`).
#[test]
fn accent_assemblies_after_variants() {
    if !have_font("latinmodern-math.otf") {
        eprintln!("latinmodern-math.otf not installed; skipped");
        return;
    }
    let expected = std::fs::read_to_string(data("otf-accents.expected")).unwrap();
    compare(&run("otf-accents-ini", "acc"), &expected);
}

/// LuaTeX's math primitives with their options (#83): skewed fractions,
/// horizontal delimiters given a width, fences given a class or a size,
/// overlay accents, accent fractions and the style of `\Unosuperscript`,
/// compared with lualatex (`otf-umath-latex.tex` produced
/// `otf-umath.expected`).
#[test]
fn math_primitive_options() {
    if !have_font("latinmodern-math.otf") {
        eprintln!("latinmodern-math.otf not installed; skipped");
        return;
    }
    let expected = std::fs::read_to_string(data("otf-umath.expected")).unwrap();
    compare(&run("otf-umath-ini", "acc"), &expected);
}

/// luaotfload says that it loaded its lookup cache at the first lookup by
/// name, if there is a lookup cache (observed with lualatex).
#[test]
fn lookup_cache_announced_for_names() {
    let dir = std::env::temp_dir().join(format!("retex-otf-{}-lookup", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let names = dir.join("var/luatex-cache/generic/names");
    std::fs::create_dir_all(&names).unwrap();
    std::fs::create_dir_all(dir.join("job")).unwrap();
    std::fs::write(names.join("luaotfload-lookup-cache.luc"), "").unwrap();
    let mut logs = Vec::new();
    for (job, font) in [
        ("file", "file:lmroman10-regular.otf"),
        ("name", "name:Latin Modern Roman"),
    ] {
        std::fs::write(
            dir.join(format!("job/{job}.tex")),
            format!(
                "\\catcode`\\{{=1 \\catcode`\\}}=2\n\\directlua{{\n  \
                 require('luaotfload-main')\n  \
                 callback.register('define_font', luaotfload.define_font)\n}}\n\
                 \\font\\a={{{font}}}\n\\end\n"
            ),
        )
        .unwrap();
        Command::new(env!("CARGO_BIN_EXE_retex"))
            .args(["-ini", "-interaction=nonstopmode", &format!("{job}.tex")])
            .env("TEXMFVAR", dir.join("var"))
            .env("TEXMFCACHE", dir.join("var"))
            .current_dir(dir.join("job"))
            .output()
            .unwrap();
        logs.push(
            std::fs::read_to_string(dir.join(format!("job/{job}.log")))
                .unwrap_or_default()
                .replace('\n', ""),
        );
    }
    let expected = format!(
        "luaotfload | cache : Lookup cache loaded from {}/luaotfload-lookup-cache.luc.",
        names.display()
    );
    assert!(!logs[0].contains("Lookup cache"), "{}", logs[0]);
    assert!(logs[1].contains(&expected), "{}", logs[1]);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A box display shows a ligature's components, also for luaotfload's
/// ligatures, which are not marked as ligatures (observed: lualatex's
/// overfull box `\\a of-fice`, not `of-\u{fb01}ce`).
#[test]
fn ligatures_shown_as_their_components() {
    if !have_font("lmroman10-regular.otf") {
        eprintln!("lmroman10-regular.otf not installed; skipped");
        return;
    }
    let dir = std::env::temp_dir().join(format!("retex-otf-{}-lig", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("l.tex"),
        r"\catcode`\{=1 \catcode`\}=2
\directlua{
  require('luaotfload-main')
  callback.register('define_font', luaotfload.define_font)
  callback.register('hpack_filter', luaotfload.node_processor)
}
\font\a={file:lmroman10-regular.otf:mode=node;+liga} at 10pt
\setbox0\hbox to 1pt{\a office}
\end
",
    )
    .unwrap();
    Command::new(env!("CARGO_BIN_EXE_retex"))
        .args(["-ini", "-interaction=nonstopmode", "l.tex"])
        .current_dir(&dir)
        .output()
        .unwrap();
    let log = std::fs::read_to_string(dir.join("l.log")).unwrap_or_default();
    assert!(log.contains("\\a of"), "{log}");
    assert!(log.contains("fice") && !log.contains('\u{fb01}'), "{log}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// `luaotfload.parsers.font_request` (luatexja reads the features of
/// requests with it), compared with lualatex (`otf-request.tex`).
#[test]
fn font_request_parser() {
    let dir = std::env::temp_dir().join(format!("retex-otf-{}-request", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    for f in ["otf-request.tex", "otf-request.lua"] {
        std::fs::copy(data(f), dir.join(f)).unwrap();
    }
    Command::new(env!("CARGO_BIN_EXE_retex"))
        .args([
            "--compat=lualatex",
            "-interaction=nonstopmode",
            "otf-request.tex",
        ])
        .current_dir(&dir)
        .output()
        .unwrap();
    let got = std::fs::read_to_string(dir.join("otf-request.out")).unwrap_or_default();
    let _ = std::fs::remove_dir_all(&dir);
    compare(
        &got,
        &std::fs::read_to_string(data("otf-request.expected")).unwrap(),
    );
}

/// The characters and parameters of OpenType fonts' Lua tables, as
/// luaotfload has them: unrounded, with italic corrections (luatexja's
/// `\\/` reads them), unicode and tounicode (`otf-chars.tex`).
#[test]
fn font_table_characters() {
    for f in ["lmroman10-italic.otf", "lmroman10-regular.otf"] {
        if !have_font(f) {
            eprintln!("{f} not installed; skipped");
            return;
        }
    }
    let dir = std::env::temp_dir().join(format!("retex-otf-{}-chars", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    for f in ["otf-chars.tex", "otf-chars.lua"] {
        std::fs::copy(data(f), dir.join(f)).unwrap();
    }
    Command::new(env!("CARGO_BIN_EXE_retex"))
        .args([
            "--compat=lualatex",
            "-interaction=nonstopmode",
            "otf-chars.tex",
        ])
        .current_dir(&dir)
        .output()
        .unwrap();
    let got = std::fs::read_to_string(dir.join("otf-chars.out")).unwrap_or_default();
    let _ = std::fs::remove_dir_all(&dir);
    compare(
        &got,
        &std::fs::read_to_string(data("otf-chars.expected")).unwrap(),
    );
}

/// lualibs' `table.swapped`, which TeX Live 2026's babel calls in its
/// bidi code (`table.swapped(node.subtypes("hlist")).line`).
#[test]
fn lualibs_table_swapped() {
    let dir = std::env::temp_dir().join(format!("retex-otf-{}-swapped", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("s.tex"),
        r"\documentclass{article}
\begin{document}
\directlua{
  local s = table.swapped({'a', 'b'}, {c = 3})
  texio.write_nl('log', 'swapped: ' .. s.a .. s.b .. s.c
    .. ' line ' .. table.swapped(node.subtypes('hlist')).line)
}
\end{document}
",
    )
    .unwrap();
    Command::new(env!("CARGO_BIN_EXE_retex"))
        .args(["--compat=lualatex", "-interaction=nonstopmode", "s.tex"])
        .current_dir(&dir)
        .output()
        .unwrap();
    let log = std::fs::read_to_string(dir.join("s.log")).unwrap_or_default();
    assert!(log.contains("swapped: 123 line 1"), "{log}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// The fontloader's definer as packages scaling a font use it (#82):
/// `read` of the font's `specification.specification` gives a table
/// that `font.define` takes, with a new id each time, and `register`
/// gives nothing (observed in lualatex, luaotfload 3.29).
#[test]
fn definers_read_gives_a_font_table() {
    if !have_font("lmroman10-regular.otf") {
        eprintln!("lmroman10-regular.otf not installed; skipped");
        return;
    }
    let dir = std::env::temp_dir().join(format!("retex-otf-{}-definers", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("d.tex"),
        r"\documentclass{article}
\begin{document}
\directlua{
  local orig = font.getfont(font.current())
  local s = orig.specification
  local tbl = fonts.definers.read(s.specification, 478413)
  local a, b = font.define(tbl), font.define(tbl)
  texio.write_nl('log', 'definers: ' .. type(tbl) .. ' ' .. tostring(b == a + 1)
    .. ' ' .. tostring((fonts.definers.register(tbl, a))) .. ' ' .. s.lookup .. ' ' .. s.forced
    .. ' ' .. tostring(s.name == s.filename) .. ' ' .. font.getfont(a).size)
  tex.definefont(true, 'scaledfont', a)
}
{\scaledfont x—x}
\end{document}
",
    )
    .unwrap();
    Command::new(env!("CARGO_BIN_EXE_retex"))
        .args(["--compat=lualatex", "-interaction=nonstopmode", "d.tex"])
        .current_dir(&dir)
        .output()
        .unwrap();
    let log = std::fs::read_to_string(dir.join("d.log")).unwrap_or_default();
    assert!(
        log.contains("definers: table true nil path otf true 478413"),
        "{log}"
    );
    assert!(!log.contains("\n! "), "{log}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// lualibs' `table.getn`: the length, nil for nil (piton builds an LPeg
/// pattern with `/ table.getn`, which LPeg refuses if it is nil).
#[test]
fn lualibs_table_getn() {
    let dir = std::env::temp_dir().join(format!("retex-otf-{}-getn", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("g.tex"),
        r"\documentclass{article}
\begin{document}
\directlua{
  local p = lpeg.Ct(lpeg.C(' ')^0) / table.getn
  texio.write_nl('log', 'getn: ' .. table.getn({1, 2, 3}) .. ' ' .. table.getn({n = 5})
    .. ' ' .. table.getn('abc') .. ' ' .. tostring((table.getn(nil))) .. ' ' .. lpeg.match(p, string.rep(' ', 2) .. 'x'))
}
\end{document}
",
    )
    .unwrap();
    Command::new(env!("CARGO_BIN_EXE_retex"))
        .args(["--compat=lualatex", "-interaction=nonstopmode", "g.tex"])
        .current_dir(&dir)
        .output()
        .unwrap();
    let log = std::fs::read_to_string(dir.join("g.log")).unwrap_or_default();
    assert!(log.contains("getn: 3 0 3 nil 2"), "{log}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// lualibs is loaded, whole, by the first use of one of its names that
/// retex does not define itself, and not before.
#[test]
fn lualibs_loaded_when_used() {
    let dir = std::env::temp_dir().join(format!("retex-otf-{}-lualibs2", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("l.lua"),
        r#"local function loaded() return tostring(package.loaded.lualibs ~= nil) end
local before = loaded() .. tostring(table.nosuch) .. tostring(nosuch) .. loaded()
local text = utilities.templates.replace("a %b% c", { b = "X" })
texio.write_nl("log", "lualibs: " .. table.concat({ before, text, loaded(),
  ("abc"):tohex(), type(dir.mkdirs), type(inspect), type(gzip.compress) }, "|"))
"#,
    )
    .unwrap();
    std::fs::write(
        dir.join("l.tex"),
        "\\documentclass{article}\n\\begin{document}\n\\directlua{dofile('l.lua')}\n\\end{document}\n",
    )
    .unwrap();
    Command::new(env!("CARGO_BIN_EXE_retex"))
        .args(["--compat=lualatex", "-interaction=nonstopmode", "l.tex"])
        .current_dir(&dir)
        .output()
        .unwrap();
    let log = std::fs::read_to_string(dir.join("l.log")).unwrap_or_default();
    let _ = std::fs::remove_dir_all(&dir);
    let expected = "lualibs: falsenilnilfalse|a X c|true|616263|function|function|function";
    assert!(log.contains(expected), "{log}");
}

/// The rest of lualibs that packages call (luatexko, luadraw, luamml, …),
/// with the results lualatex gives (observed), and LuaTeX's `sha2`.
#[test]
fn lualibs_functions() {
    let dir = std::env::temp_dir().join(format!("retex-otf-{}-lualibs", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("l.lua"),
        r#"local o = {}
local function add(...) o[#o + 1] = table.concat({...}, ",") end
add(table.concat(table.append({1, 2}, {3, 4}), " "))
add(table.concat(table.sortedkeys({b = 1, [2] = 2, [1] = 3, a = 4}), " "))
add(table.serialize({a = {1, 2, {3}}, ["b c"] = "d", f = 1.5}, "t"))
add(table.serialize({1}, "return"))
add(table.concat(string.split("a,b,,c", ","), "|"), ("  x \t"):strip())
add(file.join("a//b", "c"), file.basename("/a/b.tex"), file.nameonly("c.tar.gz"),
    file.replacesuffix("a/b.tex", "pdf"), file.dirname("/a/b/c"))
add(math.round(2.5), math.round(-2.5), math.div(-7, 2), tostring(math.odd(3)))
add(md5.hex("abc"), url.escape("a b&c/d"))
-- As lualibs, loaded by a package, leaves them (observed).
md5.sumhexa, md5.sumHEXA = md5.hex, md5.HEX
add(md5.sumHEXA("abc"))
add(("%02x"):rep(32):format(sha2.digest256("abc"):byte(1, -1)))
local h = utilities.parsers.settings_to_hash("a=1, b = x, c")
add(h.a, h["b "], h.c)
io.savedata("bin.dat", "\0\1\2\3\255\254\128\0ABCD\0\0\1\0")
local files = utilities.files
local f = files.open("bin.dat")
add(files.readcardinal2(f), files.readcardinal2(f), files.readinteger2(f),
    files.readcardinal1(f), files.readinteger1(f), files.readstring(f, 4),
    files.readfixed4(f), files.getposition(f))
files.setposition(f, 4)
add(files.readinteger4(f), files.getsize(f))
files.close(f)
texio.write_nl("log", "lualibs: " .. table.concat(o, "\n"))
"#,
    )
    .unwrap();
    std::fs::write(
        dir.join("l.tex"),
        "\\documentclass{article}\n\\begin{document}\n\\directlua{dofile('l.lua')}\n\\end{document}\n",
    )
    .unwrap();
    Command::new(env!("CARGO_BIN_EXE_retex"))
        .args(["--compat=lualatex", "-interaction=nonstopmode", "l.tex"])
        .current_dir(&dir)
        .output()
        .unwrap();
    let log = std::fs::read_to_string(dir.join("l.log")).unwrap_or_default();
    let expected = "lualibs: 1 2 3 4
1 2 a b
t={
 [\"a\"]={
  1,
  2,
  { 3 },
 },
 [\"b c\"]=\"d\",
 [\"f\"]=0x1.8p+0,
}
return { 1 }
a|b||c,x
a/b/c,b.tex,c.tar,a/b.pdf,/a/b
3,-3,-4,true
900150983cd24fb0d6963f7d28e17f72,a%20b%26c/d
900150983CD24FB0D6963F7D28E17F72
ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad
1, x,
1,515,-2,128,0,ABCD,0.00390625,16
-98304,16";
    assert!(log.contains(expected), "{log}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// `font.getparameters(id)`: a new table of the font's dimensions each
/// time, nothing for an id of no font (observed; luatexko).
#[test]
fn font_getparameters() {
    let dir = std::env::temp_dir().join(format!("retex-otf-{}-getparameters", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("p.tex"),
        r"\documentclass{article}
\font\tenrm=cmr10
\begin{document}
\directlua{
  local id = font.id('tenrm')
  local p = font.getparameters(id)
  texio.write_nl('log', 'params: ' .. p.quad .. ' ' .. p.space .. ' ' .. p.slant .. ' '
    .. tostring(p == font.getparameters(id)) .. ' ' .. table.pack(font.getparameters(9999)).n)
}
\end{document}
",
    )
    .unwrap();
    Command::new(env!("CARGO_BIN_EXE_retex"))
        .args(["--compat=lualatex", "-interaction=nonstopmode", "p.tex"])
        .current_dir(&dir)
        .output()
        .unwrap();
    let log = std::fs::read_to_string(dir.join("p.log")).unwrap_or_default();
    assert!(log.contains("params: 655361 218453 0 false 0"), "{log}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn names_cache_in_texmfcache() {
    // Observed with lualatex: luaotfload's cache is in the first writable
    // directory of TEXMFCACHE (one that openout_any accepts: here in
    // TEXMFVAR).
    let dir = std::env::temp_dir().join(format!("retex-otf-{}-cache", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    for d in ["var/c", "job"] {
        std::fs::create_dir_all(dir.join(d)).unwrap();
    }
    std::fs::write(
        dir.join("job/c.tex"),
        r"\catcode`\{=1 \catcode`\}=2
\directlua{
  require('luaotfload-main')
  callback.register('define_font', luaotfload.define_font)
}
\font\a={file:lmroman10-regular.otf}
\end
",
    )
    .unwrap();
    let var = dir.join("var");
    let cache = var.join("c");
    Command::new(env!("CARGO_BIN_EXE_retex"))
        .args(["-ini", "-interaction=nonstopmode", "c.tex"])
        .env("TEXMFVAR", &var)
        .env(
            "TEXMFCACHE",
            format!(
                "/nonexistent{}{}",
                if cfg!(windows) { ';' } else { ':' },
                cache.display()
            ),
        )
        .current_dir(dir.join("job"))
        .output()
        .unwrap();
    let log = std::fs::read_to_string(dir.join("job/c.log"))
        .unwrap_or_default()
        .replace('\n', "");
    let expected = format!(
        "Font names database loaded from {}/luatex-cache/generic/names/",
        cache.display()
    );
    assert!(log.contains(&expected), "{log}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Fonts of collections, by name and by subfont, with luaotfload's
/// `filename`, `subfont` (the font's number in the file plus one),
/// `fontname` and `fullname` as lualatex reports them for Debian's Noto
/// CJK collections (TeX Live 2025, luaotfload 3.29).
#[test]
fn fonts_of_collections() {
    let noto = Path::new("/usr/share/fonts/opentype/noto");
    for f in [
        "NotoSerifCJK-Regular.ttc",
        "NotoSerifCJK-Bold.ttc",
        "NotoSansCJK-Regular.ttc",
    ] {
        if !noto.join(f).is_file() {
            eprintln!("{f} not installed; skipped");
            return;
        }
    }
    let dir = std::env::temp_dir().join(format!("retex-otf-{}-ttc", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let requests = [
        "name:Noto Serif CJK SC",
        "name:Noto Serif CJK SC/B",
        "Noto Serif CJK SC Bold",
        "name:Noto Serif CJK SC/I",
        "name:NotoSerifCJKsc-Regular",
        "name:Noto Serif CJK SC(1)",
        "name:Noto Sans CJK JP",
        "name:Noto Sans Mono CJK SC",
        "file:NotoSerifCJK-Regular.ttc",
        "file:NotoSerifCJK-Regular.ttc(2)",
        "NotoSerifCJK-Regular(4)",
        "file:NotoSerifCJK-Regular.ttc(NotoSerifCJKkr-Regular)",
        "file:NotoSerifCJK-Regular.ttc(Noto Serif CJK KR Regular)",
        "file:NotoSerifCJK-Regular.ttc(Noto Serif CJK KR)",
    ];
    let mut tex = String::from(
        r"\catcode`\{=1 \catcode`\}=2 \catcode`\#=6
\directlua{
  require('luaotfload-main')
  callback.register('define_font', luaotfload.define_font)
  out = io.open('f.out', 'w')
}
\def\t#1{\font\x={#1}\x\directlua{
  local f = fonts.hashes.identifiers[font.current()]
  out:write(f.filename:match('[^/]*$'), ' ', f.subfont, ' ', f.fontname, ' ', f.fullname, '\string\n')
}}
",
    );
    for r in requests {
        tex.push_str(&format!("\\t{{{r}}}\n"));
    }
    tex.push_str("\\directlua{out:close()}\\end\n");
    std::fs::write(dir.join("f.tex"), tex).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_retex"))
        .args(["-ini", "-interaction=nonstopmode", "f.tex"])
        .current_dir(&dir)
        .output()
        .unwrap();
    let got = std::fs::read_to_string(dir.join("f.out"))
        .unwrap_or_else(|_| panic!("no output:\n{}", String::from_utf8_lossy(&out.stdout)));
    let expected = "\
NotoSerifCJK-Regular.ttc 3 NotoSerifCJKsc-Regular Noto Serif CJK SC
NotoSerifCJK-Bold.ttc 3 NotoSerifCJKsc-Bold Noto Serif CJK SC Bold
NotoSerifCJK-Bold.ttc 3 NotoSerifCJKsc-Bold Noto Serif CJK SC Bold
NotoSerifCJK-Regular.ttc 3 NotoSerifCJKsc-Regular Noto Serif CJK SC
NotoSerifCJK-Regular.ttc 3 NotoSerifCJKsc-Regular Noto Serif CJK SC
NotoSerifCJK-Regular.ttc 3 NotoSerifCJKsc-Regular Noto Serif CJK SC
NotoSansCJK-Regular.ttc 1 NotoSansCJKjp-Regular Noto Sans CJK JP
NotoSansCJK-Regular.ttc 8 NotoSansMonoCJKsc-Regular Noto Sans Mono CJK SC
NotoSerifCJK-Regular.ttc 1 NotoSerifCJKjp-Regular Noto Serif CJK JP
NotoSerifCJK-Regular.ttc 3 NotoSerifCJKsc-Regular Noto Serif CJK SC
NotoSerifCJK-Regular.ttc 5 NotoSerifCJKhk-Regular Noto Serif CJK HK
NotoSerifCJK-Regular.ttc 2 NotoSerifCJKkr-Regular Noto Serif CJK KR
NotoSerifCJK-Regular.ttc 2 NotoSerifCJKkr-Regular Noto Serif CJK KR
NotoSerifCJK-Regular.ttc 1 NotoSerifCJKjp-Regular Noto Serif CJK JP
";
    compare(&got, expected);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Kerning with spaces (`otf-spacekern.tex`): the glue next to a glyph
/// is changed by the font's kern between the space and the glyph, in
/// node and harf modes, as lualatex does (`otf-spacekern.expected`).
#[test]
fn kerning_with_spaces() {
    for f in [
        "Erewhon-Regular.otf",
        "lmroman10-regular.otf",
        "SourceSerifPro-Regular.otf",
    ] {
        if !have_font(f) {
            eprintln!("{f} not installed; skipped");
            return;
        }
    }
    let got = showboxes("otf-spacekern", |l| {
        l.starts_with(".\\glue")
            || l.starts_with("> \\box0")
            || l.starts_with(".\\kern")
            || l.starts_with(".\\penalty")
    });
    compare(
        &got,
        &std::fs::read_to_string(data("otf-spacekern.expected")).unwrap(),
    );
}

/// Kern features added with `fonts.handlers.otf.addfeature`
/// (`otf-addfeature.tex`, as libertinus-otf adds `hv-kern`): keys as
/// characters, glyph names and codes; summed with the font's kerns in
/// node mode, only for pairs it does not kern in base mode, ignored in
/// harf mode, as lualatex does (`otf-addfeature.expected`).
#[test]
fn added_kern_features() {
    if !have_font("LibertinusSerif-Regular.otf") {
        eprintln!("LibertinusSerif-Regular.otf not installed; skipped");
        return;
    }
    let got = showboxes("otf-addfeature", |l| {
        l.starts_with("> \\box0") || l.starts_with(".\\kern") || l.starts_with(".\\TU")
    });
    compare(
        &got,
        &std::fs::read_to_string(data("otf-addfeature.expected")).unwrap(),
    );
}

/// Substitution features added with `fonts.handlers.otf.addfeature`
/// (`otf-addgsub.tex`): single, alternate, multiple and ligature
/// substitutions and chained substitutions, with glyphs named in each
/// form the data allows, applied after the font's own features in order
/// of definition, and with discretionaries, as lualatex applies them
/// (`otf-addgsub.expected`).
#[test]
fn added_substitution_features() {
    if !have_font("EBGaramond-Regular.otf") {
        eprintln!("EBGaramond-Regular.otf not installed; skipped");
        return;
    }
    let got = showboxes("otf-addgsub", |l| {
        l.starts_with("> \\box0") || l.starts_with('.')
    });
    compare(
        &got,
        &std::fs::read_to_string(data("otf-addgsub.expected")).unwrap(),
    );
}

/// The place of the features added with `fonts.handlers.otf.addfeature`
/// among the font's own (`prepend`, `position`), their `dataset`, the
/// functions of their specifications, their scripts and characters that
/// the font lacks (`otf-addsteps.tex`), as lualatex applies them
/// (`otf-addsteps.expected`) (#131).
#[test]
fn added_features_in_steps() {
    if !have_font("EBGaramond-Regular.otf") {
        eprintln!("EBGaramond-Regular.otf not installed; skipped");
        return;
    }
    let got = showboxes("otf-addsteps", |l| l.starts_with("Q "));
    compare(
        &got,
        &std::fs::read_to_string(data("otf-addsteps.expected")).unwrap(),
    );
}

/// The glyphs that the rules of chained substitutions added with
/// `fonts.handlers.otf.addfeature` delete, keep and substitute, and the
/// lookups that `initialize` sees in the font's data
/// (`otf-addchains.tex`), as in lualatex (`otf-addchains.expected`) (#131).
#[test]
fn added_chains_and_sequences() {
    for f in ["EBGaramond-Regular.otf", "texgyrepagella-regular.otf"] {
        if !have_font(f) {
            eprintln!("{f} not installed; skipped");
            return;
        }
    }
    let got = showboxes("otf-addchains", |l| l.starts_with("Q "));
    compare(
        &got,
        &std::fs::read_to_string(data("otf-addchains.expected")).unwrap(),
    );
}

/// Arabic text in node mode in both directions, and the marks and
/// characters missing from a font in both modes (`otf-arabic.tex`), as
/// lualatex shapes them (`otf-arabic.expected`).
#[test]
fn arabic_and_missing_marks() {
    if !have_font("Amiri-Regular.ttf") {
        eprintln!("Amiri-Regular.ttf not installed; skipped");
        return;
    }
    let got = showboxes("otf-arabic", |l| l.starts_with("G "));
    compare(
        &got,
        &std::fs::read_to_string(data("otf-arabic.expected")).unwrap(),
    );
}

/// Font features defined in Lua, luaotfload's `protrusion` and `expansion`,
/// and `mode=harf` without a script (`otf-luafeatures.tex`), as lualatex
/// applies them (`otf-luafeatures.expected`).
#[test]
fn features_defined_in_lua() {
    for f in ["Amiri-Regular.ttf", "FreeSerif.otf"] {
        if !have_font(f) {
            eprintln!("{f} not installed; skipped");
            return;
        }
    }
    let got = showboxes("otf-luafeatures", |l| l.starts_with("Q "));
    compare(
        &got,
        &std::fs::read_to_string(data("otf-luafeatures.expected")).unwrap(),
    );
}

/// Kerns of variable font instances in node mode (`otf-vfkern.tex`,
/// Junicode VF and Pennstander VF): pair kerns vary with their device
/// tables at coordinates without avar, deltas rounded halves away from
/// zero, except where the device offset is 0x8000 or more, as lualatex
/// kerns them (`otf-vfkern.expected`).
#[test]
fn variable_font_kerns() {
    for f in ["JunicodeVF-Roman.ttf", "PennstanderVF.ttf"] {
        if !have_font(f) {
            eprintln!("{f} not installed; skipped");
            return;
        }
    }
    let got = showboxes("otf-vfkern", |l| {
        l.starts_with("> \\box0") || l.starts_with('.')
    });
    compare(
        &got,
        &std::fs::read_to_string(data("otf-vfkern.expected")).unwrap(),
    );
}

/// Characters sharing a glyph (`otf-duplicates.tex`, Inter's U+02BC and
/// U+2019): luaotfload keys the lookups by the glyph's lowest character,
/// so the others are not kerned in node and base modes (`’s`, `A’`,
/// tlig's `'`, Inter Display's `.”`), but are in harf mode, as lualatex
/// does (`otf-duplicates.expected`).
#[test]
fn duplicate_characters_are_not_kerned() {
    for f in ["Inter-Regular.otf", "InterDisplay-Light.otf"] {
        if !have_font(f) {
            eprintln!("{f} not installed; skipped");
            return;
        }
    }
    let got = showboxes("otf-duplicates", |l| {
        l.starts_with("> \\box0") || l.starts_with(".\\kern") || l.starts_with(".\\TU")
    });
    compare(
        &got,
        &std::fs::read_to_string(data("otf-duplicates.expected")).unwrap(),
    );
}

/// OpenType language systems (`otf-langsys.tex`): a script or language
/// that only `GSUB` or only `GPOS` has selects nothing in the other table
/// (Domitian's `DEU` is not kerned, also through babel's
/// `\foreignlanguage{german}`; Roboto Slab's `latn` gets no ligatures),
/// one neither has falls back to `dflt`, and tags compare in lowercase
/// without spaces, as lualatex does (`otf-langsys.expected`).
#[test]
fn language_systems_of_both_tables() {
    for f in [
        "Domitian-Roman.otf",
        "ETbb-Regular.otf",
        "LibertinusSans-Regular.otf",
        "RobotoSlab-Regular.otf",
    ] {
        if !have_font(f) {
            eprintln!("{f} not installed; skipped");
            return;
        }
    }
    let got = showboxes("otf-langsys", |l| {
        l.starts_with("> \\box0")
            || l.starts_with(".\\kern")
            || l.starts_with(".\\TU")
            || l.starts_with(".\\x")
    });
    compare(
        &got,
        &std::fs::read_to_string(data("otf-langsys.expected")).unwrap(),
    );
}

/// Glyph outlines from `fonts.handlers.otf.readers.loadshapes`
/// (`otf-loadshapes.tex`, as florilegium draws its initials): the glyph
/// table, names, code points, widths, boxes and CFF segments, as lualatex
/// gives them (`otf-loadshapes.expected`).
#[test]
fn loadshapes() {
    let got = showboxes("otf-loadshapes", |l| l.starts_with("SHAPE "));
    compare(
        &got,
        &std::fs::read_to_string(data("otf-loadshapes.expected")).unwrap(),
    );
}

/// Extensible delimiters asked for less than their shortest assembly keep
/// that size, vertical (a brace after a short array) and horizontal
/// (`\underbrace` of narrow boxes), as lualatex's (`otf-assembly.expected`).
#[test]
fn assemblies_at_least_their_smallest_size() {
    if !have_font("Erewhon-Math.otf") {
        eprintln!("Erewhon-Math.otf not installed; skipped");
        return;
    }
    let got = showboxes("otf-assembly", |l| {
        l.starts_with('.') || l.starts_with("> \\box")
    });
    compare(
        &got,
        &std::fs::read_to_string(data("otf-assembly.expected")).unwrap(),
    );
}

/// Compares the boxes that `tests/data/<name>.tex` shows with lualatex's
/// (`<name>.expected`); skipped without `font`.
fn compare_boxes(name: &str, font: &str) {
    if !have_font(font) {
        eprintln!("{font} not installed; skipped");
        return;
    }
    let got = showboxes(name, |l| {
        ["..", ".\\", "> \\box", "\\hbox"]
            .iter()
            .any(|p| l.starts_with(p))
    });
    let expected = std::fs::read_to_string(data(&format!("{name}.expected"))).unwrap();
    compare(&got, &expected);
}

/// Discretionaries that a ligature makes neighbours: `ef\-fi\-cient` keeps
/// its ligature in EB Garamond Italic, which has a kern after it, and
/// nothing is kerned across them.
#[test]
fn ligatures_between_discretionaries() {
    if !have_font("texgyretermes-regular.otf") {
        eprintln!("texgyretermes-regular.otf not installed; skipped");
        return;
    }
    compare_boxes("otf-neighbours", "EBGaramond-Italic.otf");
}

/// Glyphs with a negative advance, which only their charstrings have: the
/// brace of `\underbrace` below one character in Concrete Math (issue
/// #118).
#[test]
fn negative_widths_of_charstrings() {
    compare_boxes("otf-negative-width", "Concrete-Math.otf");
}

/// Accents are placed by their attachment points only when the last
/// character of the nucleus is of an OpenType math font: not
/// `\tilde{\mathbf{x}}` with a text font for `\mathbf`.
#[test]
fn accents_on_text_fonts() {
    compare_boxes("otf-text-accents", "LibertinusMath-Regular.otf");
}

/// OpenType math kerns between a character and its sub- and superscripts
/// (`MathKernInfo`), with fonts whose kerns are single values (Erewhon,
/// Garamond) or depend on the height (STIX Two, IBM Plex), as lualatex's
/// (`otf-mathkern.expected`).
#[test]
fn math_kerns_of_scripts() {
    for f in [
        "Erewhon-Math.otf",
        "STIXTwoMath-Regular.otf",
        "IBMPlexMath-Regular.otf",
        "Garamond-Math.otf",
    ] {
        if !have_font(f) {
            eprintln!("{f} not installed; skipped");
            return;
        }
    }
    let got = showboxes("otf-mathkern", |l| {
        l.starts_with('.') || l.starts_with("> \\box")
    });
    compare(
        &got,
        &std::fs::read_to_string(data("otf-mathkern.expected")).unwrap(),
    );
}

/// A script that is not a character (an accent, a box, a fraction, an
/// empty nucleus first) gets no OpenType math kern from its base (#91),
/// as in lualatex (`otf-mathkern-compound.expected`).
#[test]
fn no_math_kerns_without_a_script_character() {
    if !have_font("NewCMMath-Book.otf") {
        eprintln!("NewCMMath-Book.otf not installed; skipped");
        return;
    }
    let got = showboxes("otf-mathkern-compound", |l| {
        l.starts_with('.') || l.starts_with("> \\box")
    });
    compare(
        &got,
        &std::fs::read_to_string(data("otf-mathkern-compound.expected")).unwrap(),
    );
}

/// The `GSUB` ligatures of a text font in base mode are formed in math
/// (`\DeclareMathOperator`, `\mathrm`), as in lualatex (#89,
/// `otf-mathlig.expected`).
#[test]
fn ligatures_of_text_fonts_in_math() {
    if !have_font("NewCMMath-Book.otf") || !have_font("NewCM10-Book.otf") {
        eprintln!("New Computer Modern not installed; skipped");
        return;
    }
    let got = showboxes("otf-mathlig", |l| {
        l.starts_with('.') || l.starts_with("> \\box")
    });
    compare(
        &got,
        &std::fs::read_to_string(data("otf-mathlig.expected")).unwrap(),
    );
}

/// The `GPOS` kerns of an OpenType math font between its characters,
/// after a character without italic correction (#90), as lualatex's
/// (`otf-mathgpos.expected`).
#[test]
fn kerns_of_math_fonts_between_characters() {
    if !have_font("NewCMMath-Book.otf") {
        eprintln!("NewCMMath-Book.otf not installed; skipped");
        return;
    }
    let got = showboxes("otf-mathgpos", |l| {
        l.starts_with('.') || l.starts_with("> \\box")
    });
    compare(
        &got,
        &std::fs::read_to_string(data("otf-mathgpos.expected")).unwrap(),
    );
}

/// Runs `retex --compat=lualatex` on `tests/data/<name>.tex` and returns
/// the lines of its log that `keep` selects (from `\showbox`).
fn showboxes(name: &str, keep: impl Fn(&str) -> bool) -> String {
    let dir = std::env::temp_dir().join(format!("retex-otf-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let tex = format!("{name}.tex");
    std::fs::copy(data(&tex), dir.join(&tex)).unwrap();
    Command::new(env!("CARGO_BIN_EXE_retex"))
        .args([
            "--compat=lualatex",
            "--passes=1",
            "-interaction=nonstopmode",
            &tex,
        ])
        .current_dir(&dir)
        .output()
        .unwrap();
    let log = std::fs::read_to_string(dir.join(format!("{name}.log"))).unwrap_or_default();
    let _ = std::fs::remove_dir_all(&dir);
    log.lines()
        .filter(|l| keep(l))
        .map(|l| format!("{l}\n"))
        .collect()
}

/// A colour bitmap font in mode=harf (`otf-emoji.tex`): the glyphs'
/// codes and metrics as lualatex's (`otf-emoji.expected`), and each
/// glyph drawn once as an image with a soft mask, as lualatex draws them.
#[test]
fn colour_bitmap_glyphs() {
    if !have_font("NotoColorEmoji.ttf") {
        eprintln!("NotoColorEmoji.ttf not installed; skipped");
        return;
    }
    let name = "otf-emoji";
    let dir = std::env::temp_dir().join(format!("retex-otf-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let tex = format!("{name}.tex");
    std::fs::copy(data(&tex), dir.join(&tex)).unwrap();
    Command::new(env!("CARGO_BIN_EXE_retex"))
        .args(["--compat=lualatex", "-interaction=nonstopmode", &tex])
        .current_dir(&dir)
        .output()
        .unwrap();
    let log = std::fs::read_to_string(dir.join(format!("{name}.log"))).unwrap_or_default();
    let pdf = std::fs::read(dir.join(format!("{name}.pdf"))).unwrap_or_default();
    let _ = std::fs::remove_dir_all(&dir);
    // The last line runs into the page number of the shipout.
    let got: String = log
        .lines()
        .filter(|l| l.starts_with("G "))
        .map(|l| l.split(' ').take(6).collect::<Vec<_>>().join(" ") + "\n")
        .collect();
    compare(
        &got,
        &std::fs::read_to_string(data("otf-emoji.expected")).unwrap(),
    );
    let images = pdf
        .windows(b"/Subtype /Image".len())
        .filter(|w| w == b"/Subtype /Image")
        .count();
    assert_eq!(images, 4, "two glyph images, each with its soft mask");
}

/// A colour font with layers (`COLR`, Twemoji Mozilla) in mode=harf: each
/// colour glyph drawn as its layers, each in its palette colour, within
/// an `/ActualText` span of the character, as lualatex (TeX Live 2025)
/// draws U+1F600; in node mode, the base glyph alone.
#[test]
fn colour_layer_glyphs() {
    if !have_font("TwemojiMozilla.ttf") {
        eprintln!("TwemojiMozilla.ttf not installed; skipped");
        return;
    }
    let dir = std::env::temp_dir().join(format!("retex-otf-{}-colr", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("colr.tex"),
        "\\pdfvariable compresslevel=0\n\\documentclass{article}\n\\usepackage{fontspec}\n\
         \\newfontfamily\\X{TwemojiMozilla.ttf}[Renderer=HarfBuzz]\n\
         \\newfontfamily\\N{TwemojiMozilla.ttf}\n\
         \\begin{document}\n{\\X \u{1F600}}\n\n{\\N \u{1F37F}}\n\\end{document}\n",
    )
    .unwrap();
    Command::new(env!("CARGO_BIN_EXE_retex"))
        .args(["--compat=lualatex", "-interaction=nonstopmode", "colr.tex"])
        .env("RETEX_CACHE", &dir)
        .current_dir(&dir)
        .output()
        .unwrap();
    let pdf = std::fs::read(dir.join("colr.pdf")).unwrap_or_default();
    let _ = std::fs::remove_dir_all(&dir);
    let text = String::from_utf8_lossy(&pdf);
    // The three layers of U+1F600, as lualatex writes them.
    let span = text
        .split("/Span<</ActualText<FEFFD83DDE00>>>BDC\nq\n")
        .nth(1)
        .expect("no /ActualText span for U+1F600");
    let span = &span[..span.find("Q\nEMC").expect("span not closed")];
    let fills: Vec<&str> = span.lines().filter(|l| l.ends_with(" rg")).collect();
    assert_eq!(
        fills,
        [
            "1.0 0.8 0.30196078431373 rg",
            "0.4 0.27058823529412 0.0 rg",
            "1.0 1.0 1.0 rg"
        ]
    );
    assert_eq!(span.matches("TJ").count(), 3, "{span}");
    // The node-mode glyph is not a span of layers.
    assert_eq!(text.matches("/ActualText").count(), 1);
}

/// luaotfload's `extend=` and `slant=` (`otf-extend.tex`): the font
/// tables, TeX metrics and text matrices as lualatex's
/// (`otf-extend.expected`).
#[test]
fn extended_and_slanted_fonts() {
    for f in ["lmroman10-regular.otf", "lmroman10-italic.otf"] {
        if !have_font(f) {
            eprintln!("{f} not installed; skipped");
            return;
        }
    }
    let name = "otf-extend";
    let dir = std::env::temp_dir().join(format!("retex-otf-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let tex = format!("{name}.tex");
    std::fs::copy(data(&tex), dir.join(&tex)).unwrap();
    Command::new(env!("CARGO_BIN_EXE_retex"))
        .args(["--compat=lualatex", "-interaction=nonstopmode", &tex])
        .current_dir(&dir)
        .output()
        .unwrap();
    let log = std::fs::read_to_string(dir.join(format!("{name}.log"))).unwrap_or_default();
    let pdf = std::fs::read(dir.join(format!("{name}.pdf"))).unwrap_or_default();
    let _ = std::fs::remove_dir_all(&dir);
    let mut got: String = log
        .lines()
        .filter(|l| ["T ", "P ", "D "].iter().any(|p| l.starts_with(p)))
        .map(|l| format!("{}\n", l.trim_end_matches(" [1")))
        .collect();
    for l in String::from_utf8_lossy(&pdf).lines() {
        if l.contains(" Tm ") {
            got.push_str(l);
            got.push('\n');
        }
    }
    compare(
        &got,
        &std::fs::read_to_string(data("otf-extend.expected")).unwrap(),
    );
}

/// luaotfload's `embolden=` and fontspec's `FakeBold` (`otf-embolden.tex`,
/// issue #13): the font tables' `mode` and `width`, and the glyphs
/// stroked with `w` and `Tr` as in lualatex's output
/// (`otf-embolden.expected`).
#[test]
fn emboldened_fonts() {
    if !have_font("lmroman10-regular.otf") {
        eprintln!("lmroman10-regular.otf not installed; skipped");
        return;
    }
    let name = "otf-embolden";
    let dir = std::env::temp_dir().join(format!("retex-otf-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let tex = format!("{name}.tex");
    std::fs::copy(data(&tex), dir.join(&tex)).unwrap();
    Command::new(env!("CARGO_BIN_EXE_retex"))
        .args(["--compat=lualatex", "-interaction=nonstopmode", &tex])
        .current_dir(&dir)
        .output()
        .unwrap();
    let log = std::fs::read_to_string(dir.join(format!("{name}.log"))).unwrap_or_default();
    let pdf = std::fs::read(dir.join(format!("{name}.pdf"))).unwrap_or_default();
    let _ = std::fs::remove_dir_all(&dir);
    let mut got: String = log
        .lines()
        .filter(|l| l.starts_with("T "))
        .map(|l| format!("{l}\n"))
        .collect();
    for l in String::from_utf8_lossy(&pdf).lines() {
        if l.contains(" Tm ")
            || l.ends_with(" w")
            || l.ends_with(" Tr")
            || l.ends_with(" Tf")
            || l == "ET"
        {
            got.push_str(l);
            got.push('\n');
        }
    }
    compare(
        &got,
        &std::fs::read_to_string(data("otf-embolden.expected")).unwrap(),
    );
}

/// Font colours and boxes (`otf-color-boxes.tex`): boxes packed without
/// callbacks are coloured with the list around them, as lualatex does
/// (`otf-color-boxes.expected`).
#[test]
fn colour_carried_into_boxes() {
    if !have_font("lmroman10-regular.otf") {
        eprintln!("lmroman10-regular.otf not installed; skipped");
        return;
    }
    let got = showboxes("otf-color-boxes", |l| {
        l.starts_with('.') || l.starts_with("> \\box") || l.starts_with("\\hbox")
    });
    compare(
        &got,
        &std::fs::read_to_string(data("otf-color-boxes.expected")).unwrap(),
    );
}

/// ActualText spans of mode=harf fonts (`otf-actualtext.tex`): the
/// literals around the clusters whose glyphs do not spell their text and
/// the discretionaries around them in box displays, the spans in the PDF
/// file and the glyphs' `ToUnicode` entries (the text of their first use),
/// as lualatex's (`otf-actualtext.expected`).
#[test]
fn actual_text_spans() {
    for f in [
        "NotoSerifDevanagari-Regular.ttf",
        "NotoSerifBengali-Regular.ttf",
        "NotoSerifThai-Regular.ttf",
        "NotoSansHebrew-Regular.ttf",
        "NotoNaskhArabic-Regular.ttf",
        "texgyretermes-regular.otf",
    ] {
        if !have_font(f) {
            eprintln!("{f} not installed; skipped");
            return;
        }
    }
    let name = "otf-actualtext";
    let dir = std::env::temp_dir().join(format!("retex-otf-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let tex = format!("{name}.tex");
    std::fs::copy(data(&tex), dir.join(&tex)).unwrap();
    Command::new(env!("CARGO_BIN_EXE_retex"))
        .args([
            "--compat=lualatex",
            "--passes=1",
            "-interaction=nonstopmode",
            &tex,
        ])
        .current_dir(&dir)
        .output()
        .unwrap();
    let log = std::fs::read_to_string(dir.join(format!("{name}.log"))).unwrap_or_default();
    let pdf = std::fs::read(dir.join(format!("{name}.pdf"))).unwrap_or_default();
    let _ = std::fs::remove_dir_all(&dir);
    let mut got: String = log
        .lines()
        .filter(|l| l.starts_with('.') || l.starts_with("> \\box"))
        .map(|l| format!("{l}\n"))
        .collect();
    // `<001E> <094B>`: a ToUnicode entry.
    let cmap_entry = |l: &str| {
        let b = l.as_bytes();
        b.len() > 8 && b[0] == b'<' && b[5] == b'>' && b[6] == b' ' && b[7] == b'<'
    };
    for l in String::from_utf8_lossy(&pdf).lines() {
        if l.ends_with("BDC") || l == "EMC" || cmap_entry(l) {
            got.push_str(l);
            got.push('\n');
        }
    }
    compare(
        &got,
        &std::fs::read_to_string(data("otf-actualtext.expected")).unwrap(),
    );
}

/// Runs `retex --compat=lualatex` on the LaTeX document `tex` in a
/// directory of its own and returns its log.
fn latex_log(name: &str, tex: &str) -> String {
    let dir = std::env::temp_dir().join(format!("retex-otf-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join(format!("{name}.tex")), tex).unwrap();
    Command::new(env!("CARGO_BIN_EXE_retex"))
        .args([
            "--compat=lualatex",
            "-interaction=nonstopmode",
            &format!("{name}.tex"),
        ])
        .current_dir(&dir)
        .output()
        .unwrap();
    let log = std::fs::read_to_string(dir.join(format!("{name}.log"))).unwrap_or_default();
    let _ = std::fs::remove_dir_all(&dir);
    log
}

/// In mode=harf, heights and depths keep their sign, as lualatex (TeX
/// Live 2025) gives them: the degree sign, above the baseline, has a
/// negative depth and the underscore, below it, a negative height; in
/// node mode both are 0.
#[test]
fn harf_heights_and_depths_keep_their_sign() {
    if !have_font("texgyrepagella-regular.otf") {
        eprintln!("texgyrepagella-regular.otf not installed; skipped");
        return;
    }
    let log = latex_log(
        "signed",
        "\\documentclass{article}\n\\begin{document}\n\
         \\font\\x={file:texgyrepagella-regular.otf:mode=harf} at 20pt\n\
         \\font\\y={file:texgyrepagella-regular.otf:mode=node} at 20pt\n\
         \\message{H[\\the\\fontchardp\\x`\\\u{b0}] [\\the\\fontcharht\\x`\\_] \
         [\\the\\fontchardp\\y`\\\u{b0}] [\\the\\fontcharht\\y`\\_]}\n\\end{document}\n",
    );
    assert!(log.contains("H[-7.78pt] [-1.5pt] [0.0pt] [0.0pt]"), "{log}");
}

/// Colour fonts LuaTeX draws as images or not in colour
/// (`otf-colour.tex`, fonts from `colour-fonts/make.py`): `sbix` images
/// over outlines (drawn after the glyph) and without outlines (glyphs
/// without an image in the null font), `COLR` version 1 paint graphs
/// (their boxes in mode=harf, the base glyph's in node mode). The glyphs'
/// codes and metrics as lualatex's (TeX Live 2025, `otf-colour.expected`),
/// the images placed as lualatex places them, and identical images of the
/// two `sbix` fonts written once.
#[test]
fn colour_fonts_without_colour_layers() {
    let name = "otf-colour";
    let dir = std::env::temp_dir().join(format!("retex-otf-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let tex = format!("{name}.tex");
    std::fs::copy(data(&tex), dir.join(&tex)).unwrap();
    for f in ["sbix-outlines.ttf", "sbix.ttf", "colrv1.ttf"] {
        std::fs::copy(data("colour-fonts").join(f), dir.join(f)).unwrap();
    }
    Command::new(env!("CARGO_BIN_EXE_retex"))
        .args(["--compat=lualatex", "-interaction=nonstopmode", &tex])
        .current_dir(&dir)
        .output()
        .unwrap();
    let log = std::fs::read_to_string(dir.join(format!("{name}.log"))).unwrap_or_default();
    let pdf = std::fs::read(dir.join(format!("{name}.pdf"))).unwrap_or_default();
    let _ = std::fs::remove_dir_all(&dir);
    let got: String = log
        .lines()
        .filter(|l| l.starts_with("G "))
        .map(|l| l.split(" [").next().unwrap_or(l).to_owned() + "\n")
        .collect();
    compare(
        &got,
        &std::fs::read_to_string(data("otf-colour.expected")).unwrap(),
    );
    let text = String::from_utf8_lossy(&pdf);
    assert_eq!(
        text.matches("/Subtype /Image").count(),
        4,
        "two images, two masks"
    );
    let cms: Vec<&str> = text.lines().filter(|l| l.ends_with(" cm")).collect();
    assert_eq!(
        cms,
        [
            "19.9253 0 0 14.944 133.768 699.653 cm",
            "11.9552 0 0 19.9253 169.634 697.162 cm",
            "19.9253 0 0 14.944 133.768 678.732 cm",
            "11.9552 0 0 19.9253 153.694 676.241 cm",
        ]
    );
}

/// Runs `otf-colour-drawn.tex` with the colour fonts, with `args`: the
/// glyphs' `G` lines of the log and the PDF.
fn colour_drawn(args: &[&str]) -> (String, String) {
    let name = "otf-colour-drawn";
    let dir = std::env::temp_dir().join(format!(
        "retex-otf-{}-{name}-{}",
        std::process::id(),
        args.len()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let tex = format!("{name}.tex");
    std::fs::copy(data(&tex), dir.join(&tex)).unwrap();
    for f in ["colrv1.ttf", "colrv1-paints.ttf", "svg.ttf"] {
        std::fs::copy(data("colour-fonts").join(f), dir.join(f)).unwrap();
    }
    Command::new(env!("CARGO_BIN_EXE_retex"))
        .args(args)
        .args(["-interaction=nonstopmode", "--no-aux-dir", &tex])
        .current_dir(&dir)
        .output()
        .unwrap();
    let log = std::fs::read_to_string(dir.join(format!("{name}.log"))).unwrap_or_default();
    let pdf = std::fs::read(dir.join(format!("{name}.pdf"))).unwrap_or_default();
    let _ = std::fs::remove_dir_all(&dir);
    let g = log
        .lines()
        .filter(|l| l.starts_with("G "))
        .map(|l| l.to_owned() + "\n")
        .collect();
    (g, String::from_utf8_lossy(&pdf).into_owned())
}

/// `COLR` version 1 and SVG glyphs in mode=harf are drawn in colour, as
/// form XObjects (`/Ig<n>`), with lualatex's metrics; with
/// `--compat=lualatex`, as their base glyphs (no forms).
#[test]
fn colour_glyphs_drawn_in_colour() {
    let (g, pdf) = colour_drawn(&[]);
    let (g_compat, pdf_compat) = colour_drawn(&["--compat=lualatex"]);
    assert!(!g.is_empty());
    assert_eq!(g, g_compat, "the same metrics in both modes");
    // C to L (10), M to S (7), A and B in mode=harf: a form each.
    let drawn = |pdf: &str| {
        pdf.lines()
            .filter(|l| l.starts_with("/Ig") && l.ends_with(" Do"))
            .count()
    };
    assert_eq!(drawn(&pdf), 19);
    assert_eq!(pdf.matches("/ActualText").count(), 19);
    assert_eq!(drawn(&pdf_compat), 0);
    assert_eq!(pdf_compat.matches("/Subtype /Form").count(), 0);
    for (what, s) in [
        ("an axial shading", "/ShadingType 2"),
        ("a radial shading", "/ShadingType 3"),
        ("a multiply blend", "/BM /Multiply"),
        ("an alpha mask", "/S /Alpha"),
        ("a luminosity mask", "/S /Luminosity"),
    ] {
        assert!(pdf.contains(s), "{what}: {s}");
    }
}

/// A glyph that several characters share (Harano Aji maps U+6599 and the
/// compatibility ideograph U+F9BE to one glyph, and U+301C and U+FF5E to
/// another) is extracted as the lowest of the characters the document
/// shows with it, as with lualatex: U+6599 when U+F9BE comes first, and
/// U+FF5E when it is the only one shown (#77).
#[test]
fn shared_glyphs_extract_as_the_lowest_character_shown() {
    if !have_font("HaranoAjiMincho-Regular.otf") {
        eprintln!("HaranoAjiMincho-Regular.otf not installed; skipped");
        return;
    }
    let name = "otf-shared-glyphs";
    let dir = std::env::temp_dir().join(format!("retex-otf-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join(format!("{name}.tex")),
        "\\pdfvariable compresslevel=0\n\\documentclass{article}\n\
         \\usepackage{fontspec}\n\\setmainfont{HaranoAjiMincho-Regular.otf}\n\
         \\begin{document}\n\u{F9BE}\u{6599}\u{FF5E}\n\\end{document}\n",
    )
    .unwrap();
    Command::new(env!("CARGO_BIN_EXE_retex"))
        .args([
            "--compat=lualatex",
            "--passes=1",
            "-interaction=nonstopmode",
            &format!("{name}.tex"),
        ])
        .current_dir(&dir)
        .output()
        .unwrap();
    let pdf = std::fs::read(dir.join(format!("{name}.pdf"))).unwrap_or_default();
    let _ = std::fs::remove_dir_all(&dir);
    // The texts of the `ToUnicode` entries (`<0A2F> <6599>`).
    let texts: Vec<String> = String::from_utf8_lossy(&pdf)
        .lines()
        .filter(|l| l.len() == 13 && l.starts_with('<') && &l[5..8] == "> <")
        .map(|l| l[8..12].to_owned())
        .collect();
    let has = |t: &str| texts.iter().any(|x| x == t);
    assert!(has("6599") && has("FF5E"), "{texts:?}");
    assert!(!has("F9BE") && !has("301C"), "{texts:?}");
}

/// The text of a line in the note of a box warning keeps the ligatures a
/// font has only at private codes (EB Garamond's `f_i`), as the PDF's
/// text has them (#100).
#[test]
fn box_notes_keep_private_ligatures() {
    if !have_font("EBGaramond-Regular.otf") || !have_font("fontspec.sty") {
        eprintln!("EBGaramond-Regular.otf or fontspec not installed; skipped");
        return;
    }
    let dir = std::env::temp_dir().join(format!("retex-otf-{}-boxnote", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("t.tex"),
        r"\documentclass{article}
\usepackage{fontspec}
\setmainfont{EBGaramond-Regular.otf}
\begin{document}
\hsize=7.8cm
et enfin, efghijklmnopqrabcdefghijklmnopqrabcdefghijklmnopqr
\end{document}
",
    )
    .unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_retex"))
        .args(["--color=never", "--no-aux-dir", "t.tex"])
        .current_dir(&dir)
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&out.stderr).into_owned();
    let _ = std::fs::remove_dir_all(&dir);
    assert!(err.contains("the line: “et enfin, efghij"), "{err}");
}
