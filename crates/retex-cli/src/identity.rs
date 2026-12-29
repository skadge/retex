//! Which identity a document is written for (docs/design/pdftex-compat.md,
//! phase 8): the engine its author compiled it with, from signals in its
//! sources, read without typesetting.
//!
//! The signals are explicit requests (an editor's `% !TEX program =`
//! line, `$pdf_mode` in a `latexmkrc`, the compiler arXiv's
//! `00README.json` names) and implicit ones (an 8-bit `inputenc`, bytes
//! that are not UTF-8, xy-pic's PDF driver, a pdfTeX primitive that
//! LuaTeX lacks, `\directlua`, `fontspec`, `xeCJK`). An explicit request
//! decides; otherwise the implicit signals choose an identity when they
//! all point to one, and LuaTeX's when they disagree or are absent.
//!
//! In the default mode, the driver runs a document whose identity is
//! pdfTeX's in the pdfTeX mode ([`choose`]); `--verbose` prints all the
//! signals found ([`describe`]).

use std::path::{Path, PathBuf};

use retex_lsp::scan::{environment, has_end};

/// An engine a document can be written for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Engine {
    Luatex,
    Pdftex,
    Xetex,
}

impl Engine {
    /// The engine of a program name (`pdflatex`, `lualatex`, `xelatex`,
    /// and the plain formats' names).
    fn of_program(name: &str) -> Option<Engine> {
        match name.trim().to_ascii_lowercase().as_str() {
            "pdflatex" | "pdftex" | "latex" => Some(Engine::Pdftex),
            "lualatex" | "luatex" | "lualatex-dev" => Some(Engine::Luatex),
            "xelatex" | "xetex" => Some(Engine::Xetex),
            _ => None,
        }
    }
}

/// One reason for an identity, with where it was found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Signal {
    pub engine: Engine,
    /// An explicit request rather than a trace of the engine's features.
    pub explicit: bool,
    /// What was found, for messages (`\usepackage[latin1]{inputenc}`).
    pub what: String,
    pub file: PathBuf,
    /// 1-based; 0 for a whole file (`00README.json`).
    pub line: usize,
}

/// The result of [`detect`].
#[derive(Debug, PartialEq, Eq)]
pub struct Detection {
    pub engine: Engine,
    /// The signals, in the order they were found.
    pub signals: Vec<Signal>,
    /// The implicit signals point to more than one engine.
    pub conflict: bool,
}

/// The identity of the document whose main file is `main`: its signals
/// in the main file, the `.tex` files it inputs directly, and the
/// `latexmkrc` and `00README.json` next to it.
pub fn detect(main: &Path) -> Detection {
    let mut signals = Vec::new();
    let dir = main.parent().unwrap_or(Path::new("."));
    if let Ok(data) = std::fs::read(main) {
        scan(&data, main, &mut signals);
        for name in inputs(&data) {
            let path = dir.join(&name);
            let path = if path.extension().is_none() {
                path.with_extension("tex")
            } else {
                path
            };
            if let Ok(d) = std::fs::read(&path) {
                scan(&d, &path, &mut signals);
            }
        }
    }
    for rc in ["latexmkrc", ".latexmkrc"] {
        let path = dir.join(rc);
        if let Ok(text) = std::fs::read_to_string(&path) {
            scan_latexmkrc(&text, &path, &mut signals);
        }
    }
    let readme = dir.join("00README.json");
    if let Ok(text) = std::fs::read_to_string(&readme) {
        scan_readme(&text, &readme, &mut signals);
    }
    decide(signals)
}

/// The line `--verbose` prints for the document `main` (as given on the
/// command line, `.tex` added if it has no extension), when it has
/// signals.
pub fn describe(main: &Path) -> Option<String> {
    let main = if main.extension().is_none() {
        main.with_extension("tex")
    } else {
        main.to_path_buf()
    };
    let d = detect(&main);
    d.signals.first()?;
    let name = |e: Engine| match e {
        Engine::Luatex => "lualatex",
        Engine::Pdftex => "pdflatex",
        Engine::Xetex => "xelatex",
    };
    let at = |s: &Signal| {
        if s.line == 0 {
            s.file.display().to_string()
        } else {
            format!("{}:{}", s.file.display(), s.line)
        }
    };
    let reasons: Vec<String> = d
        .signals
        .iter()
        .take(3)
        .map(|s| format!("{} ({}, {})", s.what, name(s.engine), at(s)))
        .collect();
    Some(if d.conflict {
        format!("signals of more than one engine: {}", reasons.join("; "))
    } else {
        let note = if d.engine == Engine::Xetex {
            "; retex runs it as a lualatex document (no xelatex mode)"
        } else {
            ""
        };
        format!(
            "written for {}: {}{note}",
            name(d.engine),
            reasons.join("; ")
        )
    })
}

/// The identity retex runs the document `main` in (as given on the
/// command line, `.tex` added if it has no extension) when it is not
/// LuaTeX's: pdfTeX's, with the signal that decided it (the explicit
/// request, or the first implicit signal when they all point to pdfTeX).
pub fn choose(main: &Path) -> Option<Signal> {
    let main = if main.extension().is_none() {
        main.with_extension("tex")
    } else {
        main.to_path_buf()
    };
    let d = detect(&main);
    if d.engine != Engine::Pdftex || d.conflict {
        return None;
    }
    let first_explicit = d.signals.iter().position(|s| s.explicit);
    let i = first_explicit.unwrap_or(0);
    d.signals.into_iter().nth(i)
}

impl Signal {
    /// The signal and where it is: `\usepackage[latin1]{inputenc},
    /// main.tex:3`.
    pub fn located(&self) -> String {
        if self.line == 0 {
            format!("{}, {}", self.what, self.file.display())
        } else {
            format!("{}, {}:{}", self.what, self.file.display(), self.line)
        }
    }
}

/// Whether a document that fails in LuaTeX's mode may run again in
/// pdfTeX's ([`pdftex_failure`]): no explicit request names an engine,
/// and no signal points to LuaTeX or XeTeX.
pub fn may_rerun(main: &Path) -> bool {
    let main = if main.extension().is_none() {
        main.with_extension("tex")
    } else {
        main.to_path_buf()
    };
    detect(&main)
        .signals
        .iter()
        .all(|s| !s.explicit && s.engine == Engine::Pdftex)
}

/// The error message of a pass in LuaTeX's mode that shows a document
/// written for pdfTeX, as the reason for running it again in pdfTeX's
/// mode: a pdfTeX primitive that lualatex does not define (in a package
/// of the document's own, say), or xypdf's request for pdfTeX.
pub fn pdftex_failure(message: &str) -> Option<String> {
    if let Some(name) = message
        .strip_prefix("Undefined control sequence \\")
        .or_else(|| message.strip_prefix("undefined command \\"))
        && name.starts_with("pdf")
        && retex_engine::primitives::pdftex_only(name).is_some()
    {
        return Some(format!("\\{name} undefined in LuaTeX"));
    }
    if message.contains("pdfTeX version 1.40.0 or higher is needed") {
        return Some("xypdf needs pdfTeX".to_owned());
    }
    None
}

/// The identity of a list of signals.
fn decide(signals: Vec<Signal>) -> Detection {
    if let Some(s) = signals.iter().find(|s| s.explicit) {
        return Detection {
            engine: s.engine,
            conflict: false,
            signals,
        };
    }
    let mut engines: Vec<Engine> = signals.iter().map(|s| s.engine).collect();
    engines.dedup();
    engines.sort_by_key(|e| *e as u8);
    engines.dedup();
    let (engine, conflict) = match engines.as_slice() {
        [] => (Engine::Luatex, false),
        [one] => (*one, false),
        _ => (Engine::Luatex, true),
    };
    Detection {
        engine,
        signals,
        conflict,
    }
}

/// The text of a line before its comment (an unescaped `%`).
fn code(line: &[u8]) -> &[u8] {
    let mut i = 0;
    while i < line.len() {
        match line[i] {
            b'\\' => i += 2,
            b'%' => return &line[..i],
            _ => i += 1,
        }
    }
    line
}

/// The 8-bit encodings of `inputenc`.
const EIGHT_BIT: &[&str] = &[
    "latin1",
    "latin2",
    "latin3",
    "latin4",
    "latin5",
    "latin9",
    "latin10",
    "ascii",
    "decmulti",
    "cp850",
    "cp852",
    "cp858",
    "cp437",
    "cp437de",
    "cp865",
    "cp1250",
    "cp1252",
    "cp1257",
    "ansinew",
    "applemac",
    "macce",
    "next",
    "x-mac-roman",
];

/// Tests for the engine or for a command, which make the pdfTeX
/// primitives of their line no signal (`\ifx\pdfoutput\undefined`).
const GUARDS: &[&str] = &[
    "\\ifx",
    "\\ifdefined",
    "\\ifcsname",
    "\\@ifundefined",
    "\\ifpdf",
    "\\ifPDFTeX",
    "\\ifluatex",
    "\\ifLuaTeX",
    "\\iftutex",
    "\\sys_if_engine",
    "\\IfFormatAtLeast",
];

/// Environments whose lines are text shown or written elsewhere, not the
/// document's code (`ltnews` shows `\usepackage[latin1]{inputenc}` in a
/// `verbatim`).
const VERBATIM: &[&str] = &[
    "verbatim",
    "verbatim*",
    "Verbatim",
    "BVerbatim",
    "LVerbatim",
    "lstlisting",
    "minted",
    "comment",
    "filecontents",
    "filecontents*",
    "example",
    "tcblisting",
];

/// Packages that run in LuaTeX only.
const LUATEX_PACKAGES: &[&str] = &[
    "luatexja",
    "luacode",
    "luatexbase",
    "luaotfload",
    "lua-unicode-math",
    "luamplib",
    "lua-ul",
    "luacolor",
    "luatexko",
    "luavlna",
    "selnolig",
    "pyluatex",
    "fontspec",
    "unicode-math",
];

/// The signals of one source file. In a `.dtx` file, only the driver
/// counts: its macro code (`macrocode` environments) is the package's,
/// which tests for the engine itself (booklet's `\pdfpageheight`).
fn scan(data: &[u8], file: &Path, out: &mut Vec<Signal>) {
    let dtx = file.extension().is_some_and(|e| e == "dtx");
    let mut push = |engine, explicit, what: String, line| {
        out.push(Signal {
            engine,
            explicit,
            what,
            file: file.to_path_buf(),
            line,
        })
    };
    let mut before_class = true;
    let mut not_utf8 = false;
    // The verbatim environment or macro code the line is in.
    let mut skip_in: Option<String> = None;
    for (n, raw) in data.split(|&b| b == b'\n').enumerate() {
        let line = n + 1;
        if let Some(name) = &skip_in {
            if has_end(&String::from_utf8_lossy(raw), name) {
                skip_in = None;
            }
            continue;
        }
        if dtx && String::from_utf8_lossy(raw).contains("\\begin{macrocode}") {
            skip_in = Some("macrocode".to_owned());
            continue;
        }
        // `% !TEX program = pdflatex` (and `TS-program`), a comment.
        let lossy = String::from_utf8_lossy(raw);
        let t = lossy.trim_start();
        if let Some(rest) = t.strip_prefix('%') {
            let rest = rest.trim_start();
            if let Some(rest) = rest.strip_prefix("!TEX") {
                let rest = rest.trim_start();
                let rest = rest
                    .strip_prefix("TS-program")
                    .or_else(|| rest.strip_prefix("program"));
                if let Some(value) = rest.and_then(|r| r.trim_start().strip_prefix('='))
                    && let Some(e) = Engine::of_program(value)
                {
                    push(e, true, format!("% !TEX program = {}", value.trim()), line);
                }
            }
        }
        // Bytes in comments only do not count (a French comment in
        // Latin-1 in a document for LuaTeX).
        if !not_utf8 && std::str::from_utf8(code(raw)).is_err() {
            not_utf8 = true;
            push(
                Engine::Pdftex,
                false,
                "bytes that are not UTF-8".to_owned(),
                line,
            );
        }
        let c = String::from_utf8_lossy(code(raw)).into_owned();
        if c.contains("\\documentclass") || c.contains("\\documentstyle") {
            before_class = false;
        }
        if let Some((name, after)) = c.match_indices("\\begin").find_map(|(i, _)| {
            let (_, name, len) = environment(&c[i..])?;
            VERBATIM.contains(&name).then(|| (name, &c[i + len..]))
        }) {
            if !has_end(after, name) {
                skip_in = Some(name.to_owned());
            }
            continue;
        }
        for (prefix, pkgs) in usepackages(&c) {
            for p in &pkgs {
                match p.as_str() {
                    "inputenc" => {
                        if let Some(enc) = prefix.iter().find(|o| EIGHT_BIT.contains(&o.as_str())) {
                            push(
                                Engine::Pdftex,
                                false,
                                format!("\\usepackage[{enc}]{{inputenc}}"),
                                line,
                            );
                        }
                    }
                    p if LUATEX_PACKAGES.contains(&p) => {
                        push(Engine::Luatex, false, format!("\\usepackage{{{p}}}"), line)
                    }
                    "xeCJK" | "xltxtra" | "xunicode" => {
                        push(Engine::Xetex, false, format!("\\usepackage{{{p}}}"), line)
                    }
                    _ => {}
                }
            }
        }
        for (what, engine) in [
            ("\\UseRawInputEncoding", Engine::Pdftex),
            // Defined by inputenc for 8-bit engines only.
            ("\\DeclareUnicodeCharacter", Engine::Pdftex),
            ("\\xyoption{pdf}", Engine::Pdftex),
            ("\\directlua", Engine::Luatex),
            ("\\begin{luacode", Engine::Luatex),
        ] {
            if c.contains(what) {
                push(engine, false, what.to_owned(), line);
            }
        }
        // A line that tests for the engine or a command is written for
        // both.
        let guarded = GUARDS.iter().any(|g| c.contains(g));
        // arXiv's convention for pdflatex: `\pdfoutput=1` before the class.
        let compact: String = c.chars().filter(|ch| !ch.is_whitespace()).collect();
        if before_class && !guarded && compact.contains("\\pdfoutput=1") {
            push(Engine::Pdftex, false, "\\pdfoutput=1".to_owned(), line);
        }
        // A pdfTeX primitive that lualatex lacks, used by the document:
        // also those LuaTeX has under another name (`\pdfextension info`
        // for `\pdfinfo`), which lualatex's format does not define.
        for name in control_sequences(&c) {
            // Font maps load Type 1 fonts' files in either engine
            // (luatex85 defines them for LuaTeX): no sign of pdfTeX
            // (countriesofeurope).
            if !guarded
                && name.starts_with("pdf")
                && !matches!(name.as_str(), "pdfmapfile" | "pdfmapline")
                && retex_engine::primitives::pdftex_only(&name).is_some()
            {
                push(Engine::Pdftex, false, format!("\\{name}"), line);
            }
            if name.starts_with("XeTeX") {
                push(Engine::Xetex, false, format!("\\{name}"), line);
            }
        }
    }
}

/// The `\usepackage[options]{packages}` of a line.
fn usepackages(line: &str) -> Vec<(Vec<String>, Vec<String>)> {
    let mut out = Vec::new();
    let mut rest = line;
    while let Some(i) = rest
        .find("\\usepackage")
        .or_else(|| rest.find("\\RequirePackage"))
    {
        rest = &rest[i + 1..];
        let after = rest
            .trim_start_matches(|c: char| c.is_ascii_alphabetic())
            .trim_start();
        let (opts, after) = match after.strip_prefix('[') {
            Some(a) => match a.split_once(']') {
                Some((o, r)) => (o, r.trim_start()),
                None => break,
            },
            None => ("", after),
        };
        let Some(pkgs) = after.strip_prefix('{').and_then(|a| a.split_once('}')) else {
            continue;
        };
        let split = |s: &str| -> Vec<String> {
            s.split(',')
                .map(|x| x.trim().to_owned())
                .filter(|x| !x.is_empty())
                .collect()
        };
        out.push((split(opts), split(pkgs.0)));
    }
    out
}

/// The names of the control sequences of a line (letters only).
fn control_sequences(line: &str) -> Vec<String> {
    let mut out = Vec::new();
    let b = line.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'\\' {
            let start = i + 1;
            let mut j = start;
            while j < b.len() && b[j].is_ascii_alphabetic() {
                j += 1;
            }
            if j > start {
                out.push(line[start..j].to_owned());
            }
            i = j.max(start + 1);
        } else {
            i += 1;
        }
    }
    out
}

/// The files `\input`, `\include` and `\subfile` name in `data`.
fn inputs(data: &[u8]) -> Vec<String> {
    let mut out = Vec::new();
    for raw in data.split(|&b| b == b'\n') {
        let c = String::from_utf8_lossy(code(raw)).into_owned();
        for cmd in ["\\input{", "\\include{", "\\subfile{"] {
            let mut rest = c.as_str();
            while let Some(i) = rest.find(cmd) {
                rest = &rest[i + cmd.len()..];
                if let Some((name, r)) = rest.split_once('}') {
                    let name = name.trim();
                    if !name.is_empty() && !out.iter().any(|n| n == name) {
                        out.push(name.to_owned());
                    }
                    rest = r;
                }
            }
        }
    }
    out
}

/// `$pdf_mode = N` in a `latexmkrc`: 1 pdflatex, 4 lualatex, 5 xelatex.
fn scan_latexmkrc(text: &str, file: &Path, out: &mut Vec<Signal>) {
    for (n, line) in text.lines().enumerate() {
        let code = line.split('#').next().unwrap_or("");
        let compact: String = code.chars().filter(|c| !c.is_whitespace()).collect();
        let engine = match compact
            .strip_prefix("$pdf_mode=")
            .map(|r| r.trim_end_matches(';'))
        {
            Some("1") => Engine::Pdftex,
            Some("4") => Engine::Luatex,
            Some("5") => Engine::Xetex,
            _ => continue,
        };
        out.push(Signal {
            engine,
            explicit: true,
            what: compact,
            file: file.to_path_buf(),
            line: n + 1,
        });
    }
}

/// The compiler arXiv's `00README.json` names (`"compiler": "pdflatex"`).
fn scan_readme(text: &str, file: &Path, out: &mut Vec<Signal>) {
    let Some(i) = text.find("\"compiler\"") else {
        return;
    };
    let rest = text[i + "\"compiler\"".len()..].trim_start();
    let Some(value) = rest
        .strip_prefix(':')
        .map(str::trim_start)
        .and_then(|r| r.strip_prefix('"'))
        .and_then(|r| r.split_once('"'))
        .map(|(v, _)| v)
    else {
        return;
    };
    if let Some(engine) = Engine::of_program(value) {
        out.push(Signal {
            engine,
            explicit: true,
            what: format!("\"compiler\": \"{value}\""),
            file: file.to_path_buf(),
            line: 0,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn engine_of(src: &[u8]) -> (Engine, bool, Vec<String>) {
        let mut s = Vec::new();
        scan(src, Path::new("t.tex"), &mut s);
        let d = decide(s);
        (
            d.engine,
            d.conflict,
            d.signals.into_iter().map(|s| s.what).collect(),
        )
    }

    #[test]
    fn explicit_requests_decide() {
        let (e, _, w) = engine_of(
            b"% !TEX program = pdflatex\n\\documentclass{article}\n\\usepackage{fontspec}\n",
        );
        assert_eq!(e, Engine::Pdftex);
        assert_eq!(w[0], "% !TEX program = pdflatex");
        assert_eq!(engine_of(b"%!TEX TS-program = xelatex\n").0, Engine::Xetex);
    }

    #[test]
    fn implicit_signals() {
        assert_eq!(
            engine_of(b"\\usepackage[T1]{fontenc}\n\\usepackage[latin1]{inputenc}\n").0,
            Engine::Pdftex
        );
        assert_eq!(
            engine_of(b"\\usepackage[utf8]{inputenc}\n").0,
            Engine::Luatex
        );
        assert_eq!(engine_of(b"caf\xe9\n").0, Engine::Pdftex);
        assert_eq!(
            engine_of(b"\\usepackage[all]{xy}\\xyoption{pdf}\n").0,
            Engine::Pdftex
        );
        assert_eq!(
            engine_of(b"\\ifnum\\pdfstrcmp{a}{b}=0 x\\fi\n").0,
            Engine::Pdftex
        );
        // \pdfannot has a LuaTeX counterpart (\pdfextension annot), but
        // lualatex's format does not define it.
        assert_eq!(engine_of(b"\\pdfannot{x}\n").0, Engine::Pdftex);
        assert_eq!(
            engine_of(b"\\pdfoutput=1\n\\documentclass{article}\n").0,
            Engine::Pdftex
        );
        assert_eq!(
            engine_of(b"\\DeclareUnicodeCharacter{2192}{x}\n").0,
            Engine::Pdftex
        );
        // Tests for the engine are written for both.
        for guarded in [
            "\\ifx\\pdfoutput\\undefined\\else\\pdfoutput=1\\fi\n",
            "\\ifdefined\\pdfinfo \\pdfinfo{/Title (x)}\\fi\n",
            "\\ifpdf \\pdfcompresslevel=9 \\fi\n",
        ] {
            assert!(engine_of(guarded.as_bytes()).2.is_empty(), "{guarded}");
        }
        assert_eq!(engine_of(b"\\usepackage{xeCJK}\n").0, Engine::Xetex);
        // A comment is not a signal.
        assert!(
            engine_of(b"% \\usepackage[latin1]{inputenc}\n")
                .2
                .is_empty()
        );
    }

    #[test]
    fn text_that_is_not_the_documents_code() {
        // Shown in a verbatim environment (ltnews03.tex).
        let (e, _, w) = engine_of(
            b"\\begin{verbatim}\n\\usepackage[latin1]{inputenc}\n\\UseRawInputEncoding\n\\end{verbatim}\n",
        );
        assert_eq!((e, w.len()), (Engine::Luatex, 0));
        // On one line, and the lines after it count again.
        let (e, _, w) = engine_of(
            b"\\begin{verbatim}\\pdfpageheight\\end{verbatim}\n\\begin{lstlisting}\n\\pdfoutline\n\\end{lstlisting}\n\\usepackage[latin1]{inputenc}\n",
        );
        assert_eq!(
            (e, w),
            (
                Engine::Pdftex,
                vec!["\\usepackage[latin1]{inputenc}".to_owned()]
            )
        );
        // TeX skips the spaces before the environment's name.
        let (e, _, w) = engine_of(
            b"\\begin {verbatim}\n\\usepackage[latin1]{inputenc}\n\\end {verbatim}\n\\pdfoutline\n",
        );
        assert_eq!((e, w), (Engine::Pdftex, vec!["\\pdfoutline".to_owned()]));
        // An environment before it on the line.
        assert!(
            engine_of(b"\\begin{center}\\begin{verbatim}\n\\pdfoutline\n\\end{verbatim}\n")
                .2
                .is_empty()
        );
        // Latin-1 in comments only.
        assert_eq!(engine_of(b"x % caf\xe9\n").0, Engine::Luatex);
        // A package's own code in a .dtx (booklet.dtx).
        let mut s = Vec::new();
        scan(
            b"%    \\begin{macrocode}\n\\pdfpageheight=\\paperheight\n%    \\end{macrocode}\n",
            Path::new("t.dtx"),
            &mut s,
        );
        assert!(s.is_empty(), "{s:?}");
        // Font maps are no sign of pdfTeX.
        assert_eq!(
            engine_of(b"\\pdfmapfile{+cntryeur.map}\n").0,
            Engine::Luatex
        );
        // Packages that run in LuaTeX only.
        assert_eq!(
            engine_of(b"\\usepackage{lua-unicode-math}\n").0,
            Engine::Luatex
        );
        let (e, conflict, _) = engine_of(
            b"\\usepackage{luamml}\\usepackage{lua-ul}\n\\usepackage[latin1]{inputenc}\n",
        );
        assert_eq!((e, conflict), (Engine::Luatex, true));
    }

    #[test]
    fn disagreeing_signals_stay_with_luatex() {
        let (e, conflict, _) =
            engine_of(b"\\usepackage{fontspec}\n\\usepackage[latin1]{inputenc}\n");
        assert_eq!((e, conflict), (Engine::Luatex, true));
    }

    #[test]
    fn latexmkrc_and_readme() {
        let mut s = Vec::new();
        scan_latexmkrc("$pdf_mode = 5; # xelatex\n", Path::new("latexmkrc"), &mut s);
        scan_readme(
            "{\"process\": {\"compiler\": \"pdflatex\"}}",
            Path::new("00README.json"),
            &mut s,
        );
        assert_eq!(
            s.iter().map(|s| s.engine).collect::<Vec<_>>(),
            [Engine::Xetex, Engine::Pdftex]
        );
    }

    /// The gate's documents, written for lualatex, run as lualatex
    /// documents.
    #[test]
    fn failures_that_call_for_pdftex() {
        assert_eq!(
            pdftex_failure("undefined command \\pdfstrcmp").as_deref(),
            Some("\\pdfstrcmp undefined in LuaTeX")
        );
        assert_eq!(
            pdftex_failure("undefined command \\pdfinfo").as_deref(),
            Some("\\pdfinfo undefined in LuaTeX")
        );
        assert_eq!(
            pdftex_failure("Undefined control sequence \\pdfstrcmp").as_deref(),
            Some("\\pdfstrcmp undefined in LuaTeX")
        );
        assert_eq!(pdftex_failure("undefined command \\textbff"), None);
        assert_eq!(pdftex_failure("undefined command \\pdfmystyle"), None);
        assert!(
            pdftex_failure(
                "Package xypdf Error: pdfTeX version 1.40.0 or higher is needed for the xypdf package"
            )
            .is_some()
        );
    }

    #[test]
    fn the_gate_documents() {
        fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
            for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
                let p = e.path();
                if p.is_dir() {
                    walk(&p, out);
                } else if p.extension().is_some_and(|x| x == "tex")
                    && std::fs::read(&p)
                        .is_ok_and(|d| d.windows(14).any(|w| w == b"\\documentclass"))
                {
                    out.push(p);
                }
            }
        }
        let mut docs = Vec::new();
        walk(
            &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/gate"),
            &mut docs,
        );
        assert!(!docs.is_empty());
        let pdftex: Vec<String> = docs
            .iter()
            .filter_map(|d| choose(d).map(|s| format!("{}: {}", d.display(), s.located())))
            .collect();
        assert!(pdftex.is_empty(), "{pdftex:#?}");
    }

    /// The documents of tests/pdftex/ that carry a signal are pdflatex
    /// documents, and none is taken for another engine.
    #[test]
    fn the_pdftex_documents() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/pdftex");
        for (name, expected) in [
            ("latin1-inputenc", Some(Engine::Pdftex)),
            ("eightbit-codes", Some(Engine::Pdftex)),
            ("xy-pdf", Some(Engine::Pdftex)),
            ("pdftex-primitives", Some(Engine::Pdftex)),
            ("pdf-objects", Some(Engine::Pdftex)),
            ("utf8-t1", Some(Engine::Pdftex)),
            ("ot1-default", None),
        ] {
            let d = detect(&dir.join(format!("{name}.tex")));
            match expected {
                Some(e) => assert_eq!(d.engine, e, "{name}: {:?}", d.signals),
                None => assert!(d.signals.is_empty(), "{name}: {:?}", d.signals),
            }
            assert!(!d.conflict, "{name}");
        }
    }
}
