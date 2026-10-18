//! LuaTeX's command-line options: their effects on a run.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("retex-options-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn retex(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_retex"))
        .args(args)
        .env("RETEX_NO_SNAPSHOT", "1")
        .current_dir(dir)
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap()
}

const PLAIN: &str = "\\catcode`\\{=1 \\catcode`\\}=2 ";

#[test]
fn halt_on_error_stops_at_the_first_error() {
    let d = dir("halt");
    std::fs::write(
        d.join("h.tex"),
        format!("{PLAIN}\\undefined \\immediate\\write16{{AFTER}}\\end\n"),
    )
    .unwrap();
    let out = retex(&d, &["-ini", "-halt-on-error", "h.tex"]);
    let term = String::from_utf8_lossy(&out.stdout);
    assert_eq!(out.status.code(), Some(1));
    assert!(term.contains("! Undefined control sequence."), "{term}");
    assert!(term.contains("!  ==> Fatal error occurred, bad output DVI file produced!"));
    // The run stopped: \write16 never ran.
    assert!(!term.lines().any(|l| l == "AFTER"), "{term}");
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn unknown_options_are_reported_and_skipped() {
    let d = dir("unknown");
    std::fs::write(
        d.join("t.tex"),
        format!(
            "{PLAIN}\\directlua{{tex.enableprimitives('',tex.extraprimitives())}}\
             \\showthe\\synctex \\end\n"
        ),
    )
    .unwrap();
    let out = retex(
        &d,
        &[
            "-ini",
            "--bogus",
            "-synctex",
            "-1",
            "-interaction=nonstopmode",
            "t.tex",
        ],
    );
    let err = String::from_utf8_lossy(&out.stderr);
    let term = String::from_utf8_lossy(&out.stdout);
    assert!(err.contains("unrecognized option '--bogus'"), "{err}");
    assert!(term.contains("> -1."), "{term}");
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn output_comment_and_draftmode() {
    let d = dir("dvi");
    let doc = format!("{PLAIN}\\shipout\\hbox{{}}\\end\n");
    std::fs::write(d.join("v.tex"), &doc).unwrap();
    retex(&d, &["-ini", "-output-comment=HELLO", "v.tex"]);
    let dvi = std::fs::read(d.join("v.dvi")).unwrap();
    assert_eq!(&dvi[14..20], b"\x05HELLO");
    // -draftmode in PDF mode: no PDF is written, an existing one is kept.
    let pdf_doc = format!(
        "{PLAIN}\\directlua{{tex.enableprimitives('',tex.extraprimitives())}}\
         \\outputmode=1 \\shipout\\hbox{{x}}\\end\n"
    );
    std::fs::write(d.join("p.tex"), pdf_doc).unwrap();
    std::fs::write(d.join("p.pdf"), b"OLD").unwrap();
    let out = retex(&d, &["-ini", "-draftmode", "p.tex"]);
    let term = String::from_utf8_lossy(&out.stdout);
    assert!(
        term.contains("draftmode enabled, not changing output pdf"),
        "{term}"
    );
    assert_eq!(std::fs::read(d.join("p.pdf")).unwrap(), b"OLD");
    assert!(!d.join("p.pdf.draft").exists());
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn recorder_lists_files_read_and_written() {
    let d = dir("recorder");
    std::fs::write(d.join("inc.tex"), "\\relax\n").unwrap();
    std::fs::write(
        d.join("r.tex"),
        format!("{PLAIN}\\input inc \\immediate\\openout3=w.txt \\immediate\\write3{{a}}\\end\n"),
    )
    .unwrap();
    retex(&d, &["-ini", "-recorder", "r.tex"]);
    let fls = std::fs::read_to_string(d.join("r.fls")).unwrap();
    assert!(fls.starts_with("PWD "), "{fls}");
    for (kind, name) in [
        ("INPUT", "r.tex"),
        ("INPUT", "inc.tex"),
        ("OUTPUT", "r.log"),
        ("OUTPUT", "w.txt"),
    ] {
        assert!(
            fls.lines()
                .any(|l| l.starts_with(kind) && l.ends_with(name)),
            "{kind} {name}\n{fls}"
        );
    }
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn lua_init_script_and_standalone_lua() {
    let d = dir("lua");
    std::fs::write(
        d.join("init.lua"),
        "callback.register('start_page_number', function() texio.write('<p>') end)\n",
    )
    .unwrap();
    std::fs::write(
        d.join("v.tex"),
        format!("{PLAIN}\\shipout\\hbox{{}}\\end\n"),
    )
    .unwrap();
    let out = retex(&d, &["-ini", "--lua=init.lua", "v.tex"]);
    let term = String::from_utf8_lossy(&out.stdout);
    assert!(term.contains("(./v.tex<p>])"), "{term}");
    // --luaconly compiles, --luaonly runs (with luac's own options).
    std::fs::write(d.join("s.lua"), "print('ran', arg[1])\n").unwrap();
    let c = retex(&d, &["--luaconly", "-s", "-o", "s.luc", "s.lua"]);
    assert!(c.status.success(), "{}", String::from_utf8_lossy(&c.stderr));
    let r = retex(&d, &["--luaonly", "s.luc", "x"]);
    assert_eq!(String::from_utf8_lossy(&r.stdout).trim(), "ran\tx");
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn no_font_map_for_missing_characters() {
    // LuaTeX reads (and announces) the font map with the first character
    // it outputs; a character missing from \nullfont is not output.
    let d = dir("mapnote");
    let pre = format!(
        "{PLAIN}\\directlua{{tex.enableprimitives('',tex.extraprimitives())}}\\outputmode=1 "
    );
    std::fs::write(d.join("a.tex"), format!("{pre}\\shipout\\hbox{{a}}\\end\n")).unwrap();
    std::fs::write(
        d.join("b.tex"),
        format!("{pre}\\font\\f=cmr10 \\f\\shipout\\hbox{{a}}\\end\n"),
    )
    .unwrap();
    let a = retex(&d, &["-ini", "-interaction=nonstopmode", "a.tex"]);
    let b = retex(&d, &["-ini", "-interaction=nonstopmode", "b.tex"]);
    assert!(!String::from_utf8_lossy(&a.stdout).contains("pdftex.map"));
    assert!(String::from_utf8_lossy(&b.stdout).contains("pdftex.map"));
    let _ = std::fs::remove_dir_all(&d);
}
