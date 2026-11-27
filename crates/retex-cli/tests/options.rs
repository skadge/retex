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
fn recorder_lists_fonts() {
    // As luatex's does: the font files luaotfload loads, by name too, the
    // font map and the Type 1 fonts the PDF embeds.
    let d = dir("recorder-fonts");
    std::fs::write(
        d.join("f.tex"),
        "\\documentclass{article}\\usepackage{fontspec}\\setmainfont{TeX Gyre Pagella}\n\
         \\begin{document}x $x$\\end{document}\n",
    )
    .unwrap();
    retex(&d, &["-recorder", "--no-aux-dir", "f.tex"]);
    let fls = std::fs::read_to_string(d.join("f.fls")).unwrap();
    for file in ["texgyrepagella-regular.otf", "pdftex.map", "cmmi10.pfb"] {
        assert!(
            fls.lines()
                .any(|l| l.starts_with("INPUT ") && l.ends_with(file)),
            "{file}\n{fls}"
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
    // A script not found as given is looked for in LUATEXDIR.
    std::fs::create_dir_all(d.join("job")).unwrap();
    std::fs::copy(d.join("v.tex"), d.join("job/v.tex")).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_retex"))
        .args(["-ini", "--lua=init.lua", "v.tex"])
        .env("LUATEXDIR", &d)
        .current_dir(d.join("job"))
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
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

#[test]
#[cfg(unix)] // a shell script
fn texedit_runs_at_the_end_after_e() {
    use std::io::Write;
    let d = dir("texedit");
    std::fs::write(d.join("e.tex"), format!("{PLAIN}\n\\undefined\n\\end\n")).unwrap();
    // Observed with LuaTeX: the command runs through the shell after the
    // log is complete, with %d and %s replaced.
    let mut child = Command::new(env!("CARGO_BIN_EXE_retex"))
        .args(["-ini", "e.tex"])
        .env(
            "TEXEDIT",
            "echo \"EDIT %d %s\" > edited.txt; tail -c 4 e.log >> edited.txt",
        )
        .current_dir(&d)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(b"e\n").unwrap();
    let out = child.wait_with_output().unwrap();
    let term = String::from_utf8_lossy(&out.stdout);
    assert!(
        term.contains("You want to edit file ./e.tex at line 2"),
        "{term}"
    );
    let edited = std::fs::read_to_string(d.join("edited.txt")).unwrap();
    assert!(edited.starts_with("EDIT 2 ./e.tex\n"), "{edited}");
    let log = std::fs::read_to_string(d.join("e.log")).unwrap();
    assert!(edited.ends_with(&log[log.len() - 4..]));
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
#[cfg(unix)]
fn texmfoutput_when_the_current_directory_is_read_only() {
    use std::os::unix::fs::PermissionsExt;
    let d = dir("texmfoutput");
    let ro = d.join("ro");
    std::fs::create_dir_all(&ro).unwrap();
    std::fs::create_dir_all(d.join("out")).unwrap();
    std::fs::write(
        ro.join("m.tex"),
        format!("{PLAIN}\\immediate\\openout1=w.txt \\immediate\\closeout1 \\end\n"),
    )
    .unwrap();
    std::fs::set_permissions(&ro, std::fs::Permissions::from_mode(0o555)).unwrap();
    if std::fs::write(ro.join("probe"), "").is_ok() {
        // Running as root: the directory stays writable.
        let _ = std::fs::remove_dir_all(&d);
        return;
    }
    // Observed with LuaTeX: the log and the files written after it go to
    // TEXMFOUTPUT; without it the log cannot be written, which is fatal.
    let out = Command::new(env!("CARGO_BIN_EXE_retex"))
        .args(["-ini", "-interaction=nonstopmode", "m.tex"])
        .env("TEXMFOUTPUT", d.join("out"))
        .current_dir(&ro)
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0));
    assert!(d.join("out/m.log").is_file());
    assert!(d.join("out/w.txt").is_file());
    let out = retex(&ro, &["-ini", "-interaction=nonstopmode", "m.tex"]);
    let term = String::from_utf8_lossy(&out.stdout);
    assert_eq!(out.status.code(), Some(1));
    assert!(
        term.contains(
            "! I can't write on file `m.log'.\nPlease type another transcript file name\n\
             ! Emergency stop\n"
        ),
        "{term}"
    );
    std::fs::set_permissions(&ro, std::fs::Permissions::from_mode(0o755)).unwrap();
    let _ = std::fs::remove_dir_all(&d);
}

#[cfg(unix)]
/// Runs `retex -ini -shell-escape` in `dir` with `TEXMF_OUTPUT_DIRECTORY`
/// set to `env`, and the options `args`.
fn retex_tod(dir: &Path, env: &str, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_retex"))
        .args(["-ini", "-shell-escape"])
        .args(args)
        .env("TEXMF_OUTPUT_DIRECTORY", env)
        .current_dir(dir)
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap()
}

#[test]
#[cfg(unix)] // a shell script
fn texmf_output_directory_from_the_environment() {
    // Observed with LuaTeX: without -output-directory, the variable is the
    // output directory; with it, Lua and the commands run see the option.
    let d = dir("tod");
    std::fs::create_dir_all(d.join("env")).unwrap();
    std::fs::create_dir_all(d.join("opt")).unwrap();
    std::fs::write(
        d.join("o.tex"),
        format!(
            "{PLAIN}\\immediate\\openout1=x.txt \\immediate\\closeout1
\\directlua{{texio.write_nl('log', 'GETENV ' .. tostring(os.getenv('TEXMF_OUTPUT_DIRECTORY')))
os.execute('echo \"SHELL $TEXMF_OUTPUT_DIRECTORY\"')}}\\end\n"
        ),
    )
    .unwrap();
    let out = retex_tod(&d, "env", &["o.tex"]);
    assert!(d.join("env/x.txt").is_file());
    let log = std::fs::read_to_string(d.join("env/o.log")).unwrap();
    assert!(log.contains("GETENV env"), "{log}");
    assert!(String::from_utf8_lossy(&out.stdout).contains("SHELL env\n"));
    let out = retex_tod(&d, "env", &["-output-directory=opt", "o.tex"]);
    assert!(d.join("opt/x.txt").is_file());
    let log = std::fs::read_to_string(d.join("opt/o.log")).unwrap();
    assert!(log.contains("GETENV opt"), "{log}");
    assert!(String::from_utf8_lossy(&out.stdout).contains("SHELL opt\n"));
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn transcript_name_without_the_output_directory() {
    // Observed: luatex -output-directory=od names the log `d.log`.
    let d = dir("odlog");
    std::fs::create_dir_all(d.join("od")).unwrap();
    std::fs::write(d.join("d.tex"), format!("{PLAIN}\\end\n")).unwrap();
    let out = retex(&d, &["-ini", "-output-directory=od", "d.tex"]);
    let term = String::from_utf8_lossy(&out.stdout);
    assert!(term.contains("Transcript written on d.log."), "{term}");
    assert!(d.join("od/d.log").is_file());
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn kpse_finds_files_in_the_output_directory_with_suffixes() {
    // Observed with LuaTeX: `kpse.find_file("y")` finds `y.tex` in the
    // output directory (LaTeX's \IfFileExists{y} and \input{y} rely on
    // it).
    let d = dir("odkpse");
    std::fs::create_dir_all(d.join("od")).unwrap();
    std::fs::write(d.join("od/y.tex"), "").unwrap();
    std::fs::write(
        d.join("k.tex"),
        format!(
            "{PLAIN}\\directlua{{texio.write_nl('KPSE ' .. tostring(kpse.find_file('y') ~= nil)
.. ' ' .. tostring(kpse.find_file('y', 'tex') ~= nil))}}\\end\n"
        ),
    )
    .unwrap();
    let out = retex(&d, &["-ini", "-output-directory=od", "k.tex"]);
    let term = String::from_utf8_lossy(&out.stdout);
    assert!(term.contains("KPSE true true"), "{term}");
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
#[cfg(unix)]
fn formats_run_in_errorstopmode_by_default() {
    // Observed: `luatex -fmt=luatex` stops at an error (and with no
    // terminal input, ends the run); retex's formats are built in batch
    // mode, which must not carry over to the job.
    let d = dir("errorstop");
    let luatex = d.join("luatex");
    std::os::unix::fs::symlink(env!("CARGO_BIN_EXE_retex"), &luatex).unwrap();
    std::fs::write(d.join("u.tex"), "\\undefined x\\end\n").unwrap();
    let out = Command::new(&luatex)
        .args(["-fmt=luatex", "u.tex"])
        .env("RETEX_NO_SNAPSHOT", "1")
        .current_dir(&d)
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    let term = String::from_utf8_lossy(&out.stdout);
    assert!(term.contains("! Undefined control sequence."), "{term}");
    assert!(term.contains("Fatal error occurred"), "{term}");
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn no_document_prints_the_usage() {
    let d = dir("usage");
    let out = retex(&d, &[]);
    assert_eq!(out.status.code(), Some(2));
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.starts_with("Usage: retex [options] file.tex"), "{err}");
    // Nothing was compiled.
    assert!(!d.join("texput.log").exists());
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn a_missing_or_non_tex_document_is_reported_before_compiling() {
    let d = dir("mainfile");
    std::fs::write(d.join("paper.tex"), "\\relax\n").unwrap();
    std::fs::write(d.join("notes.md"), "# Notes\n\nSome *text*.\n").unwrap();
    std::fs::write(d.join("data.csv"), "a,b\n1,2\n").unwrap();
    let err = |args: &[&str]| {
        let out = retex(&d, args);
        assert_eq!(out.status.code(), Some(1));
        String::from_utf8_lossy(&out.stderr).into_owned()
    };
    let e = err(&["papr"]);
    assert!(e.contains("file `papr' not found"), "{e}");
    assert!(e.contains("did you mean paper.tex?"), "{e}");
    let e = err(&["notes.md"]);
    assert!(
        e.contains("`notes.md' does not look like a TeX document"),
        "{e}"
    );
    assert!(e.contains("Markdown"), "{e}");
    let e = err(&["data.csv"]);
    assert!(e.contains("no line starts with a TeX command"), "{e}");
    // Nothing was compiled.
    assert!(!d.join("texput.log").exists());
    let _ = std::fs::remove_dir_all(&d);
}

/// The manual page documents every option `--help` lists.
#[test]
fn man_page_documents_the_options() {
    let out = Command::new(env!("CARGO_BIN_EXE_retex"))
        .arg("--help")
        .output()
        .unwrap();
    let help =
        String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr);
    let page = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/retex.1"))
        .unwrap()
        .replace("\\-", "-");
    let mut n = 0;
    for line in help.lines() {
        let Some(opt) = line.trim_start().strip_prefix('-') else {
            continue;
        };
        let name: String = std::iter::once('-')
            .chain(opt.chars().take_while(|c| *c == '-' || c.is_alphanumeric()))
            .collect();
        assert!(page.contains(&name), "{name} is not in retex.1");
        n += 1;
    }
    assert!(n > 15, "{help}");
}

#[test]
#[cfg(unix)]
fn a_closed_pipe_on_standard_output_ends_quietly() {
    // `retex --version | head -1` once reported "internal error: failed
    // printing to stdout". The reading end is closed before retex starts.
    let (reader, writer) = std::io::pipe().unwrap();
    drop(reader);
    let out = Command::new(env!("CARGO_BIN_EXE_retex"))
        .arg("--help")
        .stdout(writer)
        .stderr(std::process::Stdio::piped())
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(!err.contains("internal error"), "{err}");
    use std::os::unix::process::ExitStatusExt;
    assert_eq!(
        out.status.signal(),
        Some(libc_sigpipe()),
        "{:?}",
        out.status
    );
}

#[cfg(unix)]
fn libc_sigpipe() -> i32 {
    13 // SIGPIPE on Linux and macOS
}
