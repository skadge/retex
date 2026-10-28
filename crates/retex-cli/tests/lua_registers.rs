//! LuaTeX's register tables indexed by name: `tex.dimen.hoffset` is
//! `\hoffset` (a parameter, not a `\dimendef`'d register), as the
//! marginalia package reads it. The values are those of luatex 1.22 on
//! the same file (observed).

use std::process::Command;

#[test]
fn parameters_by_name_in_register_tables() {
    let dir = std::env::temp_dir().join(format!("retex-lua-registers-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("r.tex"),
        r"\catcode`\{=1 \catcode`\}=2
\hoffset=3pt \tolerance=321 \parskip=1pt plus 2pt\relax
\directlua{
  local function try(what, f)
    local ok, v = pcall(f)
    texio.write_nl('R ' .. what .. ' ' .. (ok and tostring(v) or 'error'))
  end
  try('dimen.hoffset', function() return tex.dimen.hoffset end)
  try('getdimen.hoffset', function() return tex.getdimen('hoffset') end)
  try('count.tolerance', function() return tex.count.tolerance end)
  try('skip.parskip', function() return tex.skip.parskip.width end)
  try('dimen.tolerance', function() return tex.dimen.tolerance end)
  try('count.hoffset', function() return tex.count.hoffset end)
  try('set dimen.hoffset', function() tex.dimen.hoffset = 327680 return tex.hoffset end)
  try('setdimen hoffset', function() tex.setdimen('hoffset', 393216) return tex.hoffset end)
  try('set count.tolerance', function() tex.count.tolerance = 77 return tex.tolerance end)
  local _, e = pcall(function() return tex.dimen.nosuch end)
  texio.write_nl('R message ' .. tostring(e):match('incorrect.*'))
}
\csname end\endcsname
",
    )
    .unwrap();
    Command::new(env!("CARGO_BIN_EXE_retex"))
        .args([
            "--compat=lualatex",
            "-ini",
            "-interaction=nonstopmode",
            "r.tex",
        ])
        .current_dir(&dir)
        .output()
        .unwrap();
    let log = std::fs::read_to_string(dir.join("r.log")).unwrap_or_default();
    let got: Vec<&str> = log.lines().filter(|l| l.starts_with("R ")).collect();
    assert_eq!(
        got,
        [
            "R dimen.hoffset 196608",
            "R getdimen.hoffset 196608",
            "R count.tolerance 321",
            "R skip.parskip 65536",
            "R dimen.tolerance error",
            "R count.hoffset error",
            "R set dimen.hoffset 327680",
            "R setdimen hoffset 393216",
            "R set count.tolerance 77",
            "R message incorrect dimen name",
        ],
        "{log}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}
