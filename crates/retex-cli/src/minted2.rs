//! minted 2's commands, in process.
//!
//! minted 2 (version 2.9: `minted.sty` up to TeX Live 2024, `minted2.sty`
//! from TeX Live 2025) highlights code by running `pygmentize` through
//! the shell escape, and manages its files with a few more commands. In
//! retex's default mode these command lines are answered here, with
//! retex-highlight, whatever the shell escape mode: no program runs. Any
//! other command follows the shell escape's rules, and none is answered
//! here unless minted 2 is loaded (`\ver@minted.sty` of version 2).
//!
//! The command lines, observed with lualatex `-shell-escape` and minted
//! 2.9 (the log's `runsystem` lines), are on Unix:
//!
//! - `command -v PROGRAM && touch JOB.aex`, the test that `pygmentize`
//!   (or `python3`, for `autogobble`) is installed;
//! - `mkdir -p DIR`, `rm FILE` and `mv -f A B`, on the cache directory
//!   and minted's own files;
//! - `pygmentize -S STYLE -f latex -P commandprefix=PYG > FILE`, the
//!   macros of a style;
//! - `pygmentize -l 'LANG' -f latex -P commandprefix=PYG -F tokenmerge
//!   [-P key='value'] [-F filter:key='value'] -o OUT IN`, the
//!   highlighted code; IN is `` `kpsewhich IN || IN` `` with the
//!   `kpsewhich` package option;
//! - `python3 -c "import sys; ..."` for `autogobble`: the code's common
//!   indentation removed (Python's `textwrap.dedent`), in three parts
//!   when `firstline` or `lastline` select some lines.
//!
//! On Windows they are `for %i in (...) do set ...`, `if not exist DIR
//! mkdir DIR`, `del FILE`, `move /y A B`, and `for /f "usebackq
//! tokens=*" %a in (`kpsewhich IN`) do ... %a` with `kpsewhich`.
//!
//! minted 2.0 (still found next to documents and themes) writes `which
//! PROGRAM`, quotes its paths, gives the style's prefix
//! (`-P commandprefix=PYGdefault`), the fancyvrb options
//! (`-P "verboptions=..."`), `-P linenos` without a value and
//! `-O escapeinside="||"`, and has a shorter `autogobble` script, which
//! dedents the whole file. pygmentize's own default prefix is `PY`.
//!
//! The files written and removed are minted's: relative paths without
//! `..`, below the directory the command runs in (or absolute ones
//! there), and for `rm` and `mv` with minted's suffixes.

use std::path::{Component, Path, PathBuf};

use retex_highlight::Options;

use crate::minted::{detok_q, kpse_find, no_lexer_warning, unknown_lexer};

/// `RETEX_MINTED=external`: the installed programs run, under the shell
/// escape's rules.
pub(crate) fn external() -> bool {
    crate::minted::external()
}

/// A word of a command line: plain, an operator (`>`, `&&`, `||`), or a
/// command substitution (`` `...` ``).
#[derive(Debug, Clone, PartialEq)]
enum Word {
    Plain(String),
    Op(String),
    Backtick(String),
}

/// The words of a command line. On Unix as a shell splits them: quotes,
/// backslash escapes, operators and backticks (`None` for what minted
/// does not write: `;`, `|`, `$`, parentheses). On Windows (`windows`)
/// backslashes are path separators, except `\"` in double quotes.
fn split(cmd: &str, windows: bool) -> Option<Vec<Word>> {
    let mut words = Vec::new();
    let mut cur = String::new();
    let mut inword = false;
    let mut chars = cmd.chars().peekable();
    let flush = |words: &mut Vec<Word>, cur: &mut String, inword: &mut bool| {
        if *inword {
            words.push(Word::Plain(std::mem::take(cur)));
            *inword = false;
        }
    };
    while let Some(c) = chars.next() {
        match c {
            '\'' if !windows => {
                inword = true;
                loop {
                    match chars.next()? {
                        '\'' => break,
                        x => cur.push(x),
                    }
                }
            }
            '"' => {
                inword = true;
                loop {
                    match chars.next()? {
                        '"' => break,
                        '\\' if windows => match chars.peek() {
                            Some('"') => cur.push(chars.next()?),
                            _ => cur.push('\\'),
                        },
                        '\\' => match chars.next()? {
                            x @ ('"' | '\\' | '$' | '`') => cur.push(x),
                            '\n' => {}
                            x => {
                                cur.push('\\');
                                cur.push(x);
                            }
                        },
                        '$' | '`' if !windows => return None,
                        x => cur.push(x),
                    }
                }
            }
            '\\' if !windows => {
                inword = true;
                cur.push(chars.next()?);
            }
            '`' => {
                if inword {
                    return None;
                }
                let mut inner = String::new();
                loop {
                    match chars.next()? {
                        '`' => break,
                        x => inner.push(x),
                    }
                }
                words.push(Word::Backtick(inner));
            }
            c if c.is_whitespace() => flush(&mut words, &mut cur, &mut inword),
            '>' | '&' | '|' => {
                flush(&mut words, &mut cur, &mut inword);
                let mut op = c.to_string();
                if chars.peek() == Some(&c) {
                    op.push(chars.next()?);
                }
                if op == "&" || op == "|" {
                    return None;
                }
                words.push(Word::Op(op));
            }
            ';' | '<' | '$' | '(' | ')' if !windows => return None,
            c => {
                cur.push(c);
                inword = true;
            }
        }
    }
    flush(&mut words, &mut cur, &mut inword);
    Some(words)
}

/// The code a command reads: a path, or a file `kpsewhich` finds.
#[derive(Debug, Clone, PartialEq)]
enum Input {
    Path(String),
    Kpse(String),
}

/// A command of minted 2.
#[derive(Debug, Clone, PartialEq)]
enum Cmd {
    /// Whether `prog` is installed: `file` written if it is.
    Exists {
        prog: String,
        file: String,
    },
    Mkdir(String),
    Rm(String),
    Mv(String, String),
    /// `pygmentize -S`: the macros of `style` to `out`.
    Style {
        style: String,
        prefix: String,
        out: String,
    },
    /// `pygmentize -l`: `input` highlighted to `out`, with options
    /// `-P key=value` and filters `-F name[:key=value]`.
    Highlight {
        lexer: String,
        options: Vec<(String, String)>,
        filters: Vec<(String, String, String)>,
        out: String,
        input: Input,
    },
    /// minted's `autogobble` one-liner: `input` dedented to `out`, lines
    /// `start` to `stop` apart.
    Dedent {
        input: Input,
        out: String,
        start: i64,
        stop: i64,
    },
}

/// The program name of a word: `pygmentize` for `/usr/bin/pygmentize`
/// and `pygmentize.exe`.
fn program(word: &str) -> &str {
    let name = word.rsplit(['/', '\\']).next().unwrap_or(word);
    name.strip_suffix(".exe").unwrap_or(name)
}

fn plain(w: &Word) -> Option<&str> {
    match w {
        Word::Plain(s) => Some(s),
        _ => None,
    }
}

/// Parses a command line of minted 2 (`None` for any other).
fn parse(line: &str, windows: bool) -> Option<Cmd> {
    let line = line.trim();
    if windows {
        if let Some(c) = parse_windows(line) {
            return Some(c);
        }
        // `for /f "usebackq tokens=*" %a in (`kpsewhich IN`) do CMD %a`.
        if let Some(rest) = line.strip_prefix("for /f \"usebackq tokens=*\" %a in (`kpsewhich ") {
            let (file, cmd) = rest.split_once("`) do ")?;
            let cmd = cmd.trim_end().strip_suffix("%a")?;
            let words = split(cmd, true)?;
            return parse_words(&words, Some(Input::Kpse(file.trim().to_owned())));
        }
    }
    parse_words(&split(line, windows)?, None)
}

/// The Windows forms of `TestAppExists`, `ProvideDirectory`,
/// `DeleteFile` and `mv`.
fn parse_windows(line: &str) -> Option<Cmd> {
    if let Some(rest) = line
        .strip_prefix("for ^%i in (")
        .or_else(|| line.strip_prefix("for %i in ("))
    {
        let (progs, rest) = rest.split_once(')')?;
        let prog = program(progs.split_whitespace().next()?).to_owned();
        let file = rest.split(">>").nth(1)?.trim().to_owned();
        return Some(Cmd::Exists { prog, file });
    }
    if let Some(rest) = line.strip_prefix("if not exist ") {
        let (dir, again) = rest.split_once(" mkdir ")?;
        return (dir.trim() == again.trim()).then(|| Cmd::Mkdir(dir.trim().to_owned()));
    }
    let words = split(line, true)?;
    let w: Vec<&str> = words.iter().map(plain).collect::<Option<_>>()?;
    match w.as_slice() {
        ["del", f] => Some(Cmd::Rm((*f).to_owned())),
        ["move", "/y", a, b] => Some(Cmd::Mv((*a).to_owned(), (*b).to_owned())),
        _ => None,
    }
}

fn parse_words(words: &[Word], kpse: Option<Input>) -> Option<Cmd> {
    let (first, rest) = words.split_first()?;
    let first = plain(first)?;
    match (first, rest) {
        ("command", [v, prog, Word::Op(and), touch, file]) => {
            (plain(v)? == "-v" && and == "&&" && plain(touch)? == "touch").then_some(())?;
            Some(Cmd::Exists {
                prog: program(plain(prog)?).to_owned(),
                file: plain(file)?.to_owned(),
            })
        }
        // minted 2.0's.
        ("which", [prog, Word::Op(and), touch, file]) => {
            (and == "&&" && plain(touch)? == "touch").then_some(())?;
            Some(Cmd::Exists {
                prog: program(plain(prog)?).to_owned(),
                file: plain(file)?.to_owned(),
            })
        }
        ("mkdir", [p, d]) if plain(p)? == "-p" => Some(Cmd::Mkdir(plain(d)?.to_owned())),
        ("rm", [f]) => Some(Cmd::Rm(plain(f)?.to_owned())),
        ("mv", [f, a, b]) if plain(f)? == "-f" => {
            Some(Cmd::Mv(plain(a)?.to_owned(), plain(b)?.to_owned()))
        }
        _ if program(first) == "pygmentize" => pygmentize(rest, kpse),
        _ if matches!(program(first), "python" | "python3") => dedent_command(rest, kpse),
        _ => None,
    }
}

/// The input of a backtick word `kpsewhich F || F`.
fn kpsewhich(inner: &str) -> Option<Input> {
    let words = split(inner, false)?;
    match words.as_slice() {
        [Word::Plain(k), Word::Plain(f), Word::Op(or), Word::Plain(g)]
            if k == "kpsewhich" && or == "||" && f == g =>
        {
            Some(Input::Kpse(f.clone()))
        }
        [Word::Plain(k), Word::Plain(f)] if k == "kpsewhich" => Some(Input::Kpse(f.clone())),
        _ => None,
    }
}

fn pygmentize(args: &[Word], kpse: Option<Input>) -> Option<Cmd> {
    let mut style = None;
    let mut lexer = None;
    let mut out = None;
    let mut input = kpse;
    let mut options = Vec::new();
    let mut filters = Vec::new();
    let mut it = args.iter();
    while let Some(w) = it.next() {
        match w {
            Word::Op(op) if op == ">" => out = Some(plain(it.next()?)?.to_owned()),
            Word::Op(_) => return None,
            Word::Backtick(b) => input = Some(kpsewhich(b)?),
            Word::Plain(a) => match a.as_str() {
                "-S" => style = Some(plain(it.next()?)?.to_owned()),
                "-l" => lexer = Some(plain(it.next()?)?.to_owned()),
                "-o" => out = Some(plain(it.next()?)?.to_owned()),
                "-f" => {
                    if plain(it.next()?)? != "latex" {
                        return None;
                    }
                }
                // `-P key` is `key=True`; `-O` has options separated by
                // commas.
                "-P" => {
                    let o = plain(it.next()?)?;
                    let (k, v) = o.split_once('=').unwrap_or((o, "True"));
                    options.push((k.to_owned(), v.to_owned()));
                }
                "-O" => {
                    for o in plain(it.next()?)?.split(',').filter(|o| !o.is_empty()) {
                        let (k, v) = o.split_once('=').unwrap_or((o, "True"));
                        options.push((k.to_owned(), v.to_owned()));
                    }
                }
                "-F" => {
                    let f = plain(it.next()?)?;
                    let (name, kv) = f.split_once(':').unwrap_or((f, ""));
                    let (k, v) = kv.split_once('=').unwrap_or((kv, ""));
                    filters.push((name.to_owned(), k.to_owned(), v.to_owned()));
                }
                a if a.starts_with('-') => return None,
                a => {
                    if input.is_some() {
                        return None;
                    }
                    input = Some(Input::Path(a.to_owned()));
                }
            },
        }
    }
    let out = out?;
    let prefix = options
        .iter()
        .rev()
        .find(|(k, _)| k == "commandprefix")
        .map_or("PY", |(_, v)| v)
        .to_owned();
    match (style, lexer) {
        (Some(style), None) if input.is_none() => Some(Cmd::Style { style, prefix, out }),
        (None, Some(lexer)) => Some(Cmd::Highlight {
            lexer,
            options,
            filters,
            out,
            input: input?,
        }),
        _ => None,
    }
}

/// A Python string literal's text: `"a\"b"` is `a"b`.
fn py_string(s: &str) -> Option<(String, &str)> {
    let s = s.strip_prefix('"')?;
    let mut out = String::new();
    let mut chars = s.char_indices();
    while let Some((i, c)) = chars.next() {
        match c {
            '"' => return Some((out, &s[i + 1..])),
            '\\' => match chars.next()?.1 {
                c @ ('\\' | '"' | '\'') => out.push(c),
                c => {
                    out.push('\\');
                    out.push(c);
                }
            },
            c => out.push(c),
        }
    }
    None
}

/// minted's `autogobble` command: `-c SCRIPT [FILE]`.
fn dedent_command(args: &[Word], kpse: Option<Input>) -> Option<Cmd> {
    let (c, rest) = args.split_first()?;
    if plain(c)? != "-c" {
        return None;
    }
    let (script, rest) = rest.split_first()?;
    let script = plain(script)?;
    // minted 2.0's: the whole file.
    if let Some(s) =
        script.strip_prefix("import sys; import textwrap; from io import open; f = open(")
    {
        if !rest.is_empty() || !script.contains("f.write(textwrap.dedent(t));") {
            return None;
        }
        let (input, s) = py_string(s)?;
        let i = s.find("f = open(")? + "f = open(".len();
        let (out, _) = py_string(&s[i..])?;
        return Some(Cmd::Dedent {
            input: Input::Path(input),
            out,
            start: 0,
            stop: -1,
        });
    }
    // The script of minted 2.9 (all of it but the names and numbers).
    if !script.starts_with("import sys; import os; import textwrap; from io import open;")
        || !script.contains("[f.write(textwrap.dedent(\"\".join(x))) for x in (t_opt[0:s], t_opt[s:e], t_opt[e:]) if x and t is not None];")
    {
        return None;
    }
    let path_after = |key: &str| -> Option<String> {
        let i = script.find(key)? + key.len();
        let rest = script[i..].strip_prefix("os.path.expanduser(os.path.expandvars(")?;
        Some(py_string(rest)?.0)
    };
    let number = |key: &str| -> Option<i64> {
        let i = script.find(key)? + key.len();
        let n = script[i..].split(';').next()?.trim();
        n.parse().ok()
    };
    let input = if script.contains("fname = sys.argv[1];") {
        match rest {
            [Word::Backtick(b)] => kpsewhich(b)?,
            [] => kpse?,
            _ => return None,
        }
    } else {
        if !rest.is_empty() {
            return None;
        }
        Input::Path(path_after("fname = ")?)
    };
    Some(Cmd::Dedent {
        input,
        out: path_after("tmpfname = ")?,
        start: number("fvstartnum = ")?,
        stop: number("fvstopnum = ")?,
    })
}

/// Python's `textwrap.dedent`: lines of blanks (spaces and tabs) emptied,
/// then the indentation all other lines start with removed.
fn dedent(text: &str) -> String {
    let lines: Vec<&str> = text
        .split('\n')
        .map(|l| {
            if l.bytes().all(|b| b == b' ' || b == b'\t') {
                ""
            } else {
                l
            }
        })
        .collect();
    let mut margin: Option<&str> = None;
    for l in lines.iter().filter(|l| !l.is_empty()) {
        let indent = &l[..l.len() - l.trim_start_matches([' ', '\t']).len()];
        margin = Some(match margin {
            None => indent,
            Some(m) => {
                let n = m
                    .bytes()
                    .zip(indent.bytes())
                    .take_while(|(a, b)| a == b)
                    .count();
                &m[..n]
            }
        });
    }
    let margin = margin.unwrap_or("");
    lines
        .iter()
        .map(|l| l.strip_prefix(margin).unwrap_or(l))
        .collect::<Vec<_>>()
        .join("\n")
}

/// The lines of a file as Python reads them (`readlines`, newlines
/// translated): each with its `\n`, the last one maybe without.
fn read_lines(text: &str) -> Vec<String> {
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    text.split_inclusive('\n').map(str::to_owned).collect()
}

/// minted's autogobble: the parts before line `start`, up to line `stop`
/// (to the end if it is not positive) and after, each dedented.
fn dedent_parts(text: &str, start: i64, stop: i64) -> String {
    let t = read_lines(text);
    let len = t.len() as i64;
    let s = (start - 1).max(0);
    let e = if stop > 0 { s.max(stop) } else { len };
    let (s, e) = (s.min(len) as usize, e.min(len) as usize);
    let mut out = String::new();
    for part in [&t[..s], &t[s..e], &t[e..]] {
        if !part.is_empty() {
            out.push_str(&dedent(&part.concat()));
        }
    }
    out
}

/// The path `p` of a command run in `dir`, if it is one minted 2 may
/// write: relative without `..` (below `dir`), or absolute below `dir` or
/// the current directory.
fn writable(dir: &Path, p: &str) -> Option<PathBuf> {
    let path = Path::new(p);
    if path.is_absolute() {
        let parent = path.parent()?.canonicalize().ok()?;
        let inside = |d: &Path| d.canonicalize().is_ok_and(|d| parent.starts_with(d));
        return (inside(dir) || inside(Path::new("."))).then(|| path.to_owned());
    }
    path.components()
        .all(|c| matches!(c, Component::Normal(_) | Component::CurDir))
        .then(|| dir.join(path))
}

/// Whether `p` is a file of minted 2's: its code, outputs and caches.
fn mintedfile(p: &str) -> bool {
    [
        ".pyg",
        ".pygtex",
        ".pygstyle",
        ".aex",
        ".mintedcmd",
        ".mintedmd5",
    ]
    .iter()
    .any(|s| p.ends_with(s))
}

/// The file of input `i`, for a command run in `dir`.
fn find(dir: &Path, i: &Input) -> Option<PathBuf> {
    let name = match i {
        Input::Path(p) | Input::Kpse(p) => p,
    };
    let p = Path::new(name);
    if p.is_relative() && dir.join(p).is_file() {
        return Some(dir.join(p));
    }
    if p.is_file() {
        return Some(p.to_owned());
    }
    match i {
        Input::Kpse(f) => kpse_find(f),
        Input::Path(_) => None,
    }
}

fn read(path: &Path) -> std::io::Result<String> {
    std::fs::read(path).map(|d| String::from_utf8_lossy(&d).into_owned())
}

/// Whether a Pygments boolean option is true: `True`, `1`, `yes`, `on`.
fn boolean(v: &str) -> Option<&'static str> {
    match v.to_ascii_lowercase().as_str() {
        "true" | "1" | "yes" | "on" => Some("true"),
        "false" | "0" | "no" | "off" | "none" => Some("false"),
        _ => None,
    }
}

/// The options of `pygmentize -l LEXER -f latex` with `-P` options and
/// `-F` filters, as retex-highlight's: Pygments' defaults (`stripnl`, no
/// `tokenmerge`) and its LaTeX formatter's `Verbatim`.
fn options(
    lexer: &str,
    options: &[(String, String)],
    filters: &[(String, String, String)],
) -> Result<Options, String> {
    let mut opts = Options {
        lexer: lexer.to_owned(),
        commandprefix: "PY".to_owned(),
        literalenvname: "Verbatim".to_owned(),
        stripnl: true,
        tokenmerge: false,
        ..Options::default()
    };
    let set = |opts: &mut Options, k: &str, v: &str| {
        opts.set(k, v)
            .map_err(|e| format!("pygmentize: {}", detok_q(&e.to_string())))
    };
    for (k, v) in options {
        match k.as_str() {
            "stripnl" | "stripall" | "mathescape" | "texcomments" | "startinline" | "linenos" => {
                let b = boolean(v).ok_or_else(|| {
                    format!("pygmentize: invalid value {} for option {k}", detok_q(v))
                })?;
                set(&mut opts, k, b)?;
            }
            "commandprefix" | "escapeinside" | "linenostart" | "linenostep" | "verboptions" => {
                set(&mut opts, k, v)?
            }
            // No difference here: the encodings (UTF-8), Python 2, PHP's
            // function names and the style (of `-S` only).
            _ => {}
        }
    }
    for (name, k, v) in filters {
        match (name.as_str(), k.as_str()) {
            ("tokenmerge", _) => opts.tokenmerge = true,
            ("gobble", "n") => set(&mut opts, "gobblefilter", v)?,
            ("codetagify", "codetags") => set(&mut opts, "codetagify", v)?,
            ("codetagify", "") => set(&mut opts, "codetagify", "XXX TODO FIXME BUG NOTE")?,
            ("keywordcase", "case") => set(&mut opts, "keywordcase", v)?,
            _ => return Err(format!("pygmentize: filter {} is unknown", detok_q(name))),
        }
    }
    // Observed: with `escapeinside`, the filters other than `tokenmerge`
    // change nothing.
    if opts.escapeinside.is_some() {
        opts.gobblefilter = 0;
        opts.codetagify.clear();
        opts.keywordcase = retex_highlight::Case::None;
    }
    Ok(opts)
}

/// Writes `text` to `path`: an error message if it cannot.
fn write(path: &Path, text: &str) -> Result<(), String> {
    std::fs::write(path, text).map_err(|e| format!("cannot write {}: {e}\n", path.display()))
}

/// Runs `cmd` in `dir`: its exit status and output.
fn run(dir: &Path, cmd: &Cmd) -> (i32, Vec<u8>) {
    let result = match cmd {
        Cmd::Exists { file, .. } => {
            let path = dir.join(file);
            // On Windows, minted reads the program's path from the file.
            write(&path, if cfg!(windows) { "pygmentize" } else { "" })
        }
        Cmd::Mkdir(d) => std::fs::create_dir_all(dir.join(d))
            .map_err(|e| format!("mkdir: cannot create {d}: {e}\n")),
        Cmd::Rm(f) => {
            std::fs::remove_file(dir.join(f)).map_err(|e| format!("rm: cannot remove {f}: {e}\n"))
        }
        Cmd::Mv(a, b) => {
            std::fs::rename(dir.join(a), dir.join(b)).map_err(|e| format!("mv: {a}: {e}\n"))
        }
        Cmd::Style { style, prefix, out } => {
            let path = dir.join(out);
            // Observed: an empty line before the macros and one after.
            match retex_highlight::style_defs(style, prefix) {
                Some(defs) => write(&path, &format!("\n{defs}\n")),
                None => {
                    // The shell has made the file, empty: minted reports
                    // the style.
                    let _ = write(&path, "");
                    Err(format!("pygmentize: style {style} is unknown\n"))
                }
            }
        }
        Cmd::Highlight {
            lexer,
            options: o,
            filters,
            out,
            input,
        } => highlight(dir, lexer, o, filters, out, input),
        Cmd::Dedent {
            input,
            out,
            start,
            stop,
        } => {
            let path = dir.join(out);
            match find(dir, input).map(|p| read(&p)) {
                Some(Ok(text)) => write(&path, &dedent_parts(&text, *start, *stop)),
                // Without the file, minted's script removes the output.
                _ => std::fs::remove_file(&path)
                    .map_err(|e| format!("python: cannot remove {out}: {e}\n")),
            }
        }
    };
    match result {
        Ok(()) => (0, Vec::new()),
        Err(e) => (1, e.into_bytes()),
    }
}

fn highlight(
    dir: &Path,
    lexer: &str,
    o: &[(String, String)],
    filters: &[(String, String, String)],
    out: &str,
    input: &Input,
) -> Result<(), String> {
    let path = dir.join(out);
    let name = match input {
        Input::Path(p) | Input::Kpse(p) => p,
    };
    let code = match find(dir, input).map(|p| read(&p)) {
        Some(Ok(code)) => code,
        _ => return Err(format!("pygmentize: cannot read input file {name}\n")),
    };
    // An error goes to the file minted inputs: in the document, at the
    // listing.
    let error = |m: &str| {
        let _ = write(
            &path,
            &format!(
                "\\PackageError{{minted}}{{{m}}}{{retex highlights minted's code itself.}}%\n"
            ),
        );
        Err(format!("pygmentize: {m}\n"))
    };
    let opts = match options(lexer, o, filters) {
        Ok(opts) => opts,
        Err(e) => return error(&e),
    };
    let mut text = match retex_highlight::highlight(&code, &opts) {
        Ok(t) => t,
        Err(retex_highlight::Error::UnknownLexer(l)) => return error(&unknown_lexer(&l)),
        Err(e) => return error(&detok_q(&e.to_string())),
    };
    if !retex_highlight::has_lexer(&opts.lexer) {
        text.insert_str(0, &no_lexer_warning(&opts.lexer, "pygmentize"));
    }
    write(&path, &text)
}

/// The paths `cmd` writes or removes, all of which must be minted's.
fn allowed(dir: &Path, cmd: &Cmd) -> bool {
    match cmd {
        Cmd::Exists { prog, file } => {
            matches!(prog.as_str(), "pygmentize" | "python" | "python3")
                && file.ends_with(".aex")
                && writable(dir, file).is_some()
        }
        Cmd::Mkdir(d) => writable(dir, d).is_some(),
        Cmd::Rm(f) => mintedfile(f) && writable(dir, f).is_some(),
        Cmd::Mv(a, b) => [a, b]
            .iter()
            .all(|p| p.ends_with(".pygtex") && writable(dir, p).is_some()),
        Cmd::Style { out, .. } | Cmd::Highlight { out, .. } | Cmd::Dedent { out, .. } => {
            mintedfile(out) && writable(dir, out).is_some()
        }
    }
}

/// Runs command `c` in process if it is minted 2's (see
/// [`crate::setup::command_hook`]).
pub fn command(c: &retex_lua::Command) -> Option<(i32, Vec<u8>)> {
    if !c.minted2 || external() {
        return None;
    }
    let cmd = parse(c.line, cfg!(windows))?;
    if !allowed(c.dir, &cmd) {
        return None;
    }
    if c.dry {
        return Some((0, Vec::new()));
    }
    Some(run(c.dir, &cmd))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(line: &str) -> Option<Cmd> {
        parse(line, false)
    }

    #[test]
    fn unix_command_lines() {
        assert_eq!(
            p("command -v pygmentize && touch t.aex"),
            Some(Cmd::Exists {
                prog: "pygmentize".into(),
                file: "t.aex".into()
            })
        );
        assert_eq!(
            p("mkdir -p _minted-t"),
            Some(Cmd::Mkdir("_minted-t".into()))
        );
        assert_eq!(p("rm build//t.pyg"), Some(Cmd::Rm("build//t.pyg".into())));
        assert_eq!(
            p("mv -f _minted-t/A.pygtex _minted-t/listing1.pygtex"),
            Some(Cmd::Mv(
                "_minted-t/A.pygtex".into(),
                "_minted-t/listing1.pygtex".into()
            ))
        );
        assert_eq!(
            p("pygmentize -S monokai -f latex -P commandprefix=PYG > _minted-t/monokai.pygstyle"),
            Some(Cmd::Style {
                style: "monokai".into(),
                prefix: "PYG".into(),
                out: "_minted-t/monokai.pygstyle".into()
            })
        );
        let Some(Cmd::Highlight {
            lexer,
            options,
            filters,
            out,
            input,
        }) = p(
            "pygmentize -l 'python' -f latex -P commandprefix=PYG -F tokenmerge -P stripnl='False' -P mathescape='True' -P escapeinside='||' -F gobble:n='2' -F codetagify:codetags='TODO' -o _minted-t/52.pygtex t.pyg",
        )
        else {
            panic!()
        };
        assert_eq!(lexer, "python");
        assert_eq!(out, "_minted-t/52.pygtex");
        assert_eq!(input, Input::Path("t.pyg".into()));
        assert_eq!(options[3], ("escapeinside".into(), "||".into()));
        assert_eq!(
            filters,
            vec![
                ("tokenmerge".into(), "".into(), "".into()),
                ("gobble".into(), "n".into(), "2".into()),
                ("codetagify".into(), "codetags".into(), "TODO".into())
            ]
        );
        let Some(Cmd::Highlight { input, .. }) = p(
            "pygmentize -l 'c' -f latex -P commandprefix=PYG -F tokenmerge -o _minted-t/5C.pygtex `kpsewhich code.c || code.c`",
        ) else {
            panic!()
        };
        assert_eq!(input, Input::Kpse("code.c".into()));
        // minted 2.0's forms.
        assert_eq!(
            p("which pygmentize && touch presentation.aex"),
            Some(Cmd::Exists {
                prog: "pygmentize".into(),
                file: "presentation.aex".into()
            })
        );
        assert_eq!(
            p("mkdir -p \".minted-presentation\""),
            Some(Cmd::Mkdir(".minted-presentation".into()))
        );
        let Some(Cmd::Highlight { options, out, .. }) = p(
            "pygmentize -l json -f latex -F tokenmerge  -P style=default -P commandprefix=PYGdefault -P linenos -O escapeinside=\"||\" -P \"verboptions=,frame=none,fontsize=\\tiny\" -o \".minted-p/A.pygtex\" \"p.pyg\"",
        ) else {
            panic!()
        };
        assert_eq!(out, ".minted-p/A.pygtex");
        assert_eq!(options[2], ("linenos".into(), "True".into()));
        assert_eq!(options[3], ("escapeinside".into(), "||".into()));
        assert_eq!(
            options[4],
            ("verboptions".into(), ",frame=none,fontsize=\\tiny".into())
        );
        assert_eq!(
            p(
                r#"python -c "import sys; import textwrap; from io import open; f = open(\"p.pyg\", \"r\", encoding=\"utf8\"); t = f.read(); f.close(); f = open(\"q.pyg\", \"w\", encoding=\"utf8\"); f.write(textwrap.dedent(t)); f.close();""#
            ),
            Some(Cmd::Dedent {
                input: Input::Path("p.pyg".into()),
                out: "q.pyg".into(),
                start: 0,
                stop: -1
            })
        );
        // Not minted's.
        assert_eq!(p("rm -rf /"), None);
        assert_eq!(p("pygmentize -l c -o x.pygtex a.c; rm x"), None);
        assert_eq!(p("pygmentize -l c -f html -o x.pygtex a.c"), None);
        assert_eq!(p("uname -s > \"t.w18\""), None);
        assert_eq!(p("echo $HOME"), None);
    }

    const SCRIPT: &str = r#"python3 -c "import sys; import os; import textwrap; from io import open; fname = os.path.expanduser(os.path.expandvars(\"code.py\")); f = open(fname, \"r\", encoding=\"UTF8\") if os.path.isfile(fname) else None; t = f.readlines() if f is not None else None; t_opt = t if t is not None else []; f.close() if f is not None else None; tmpfname = os.path.expanduser(os.path.expandvars(\"build/t.pyg\")); f = open(tmpfname, \"w\", encoding=\"UTF8\") if t is not None else None; fvstartnum = 2; fvstopnum = -1; s = max(0, fvstartnum-1); e = max(s, fvstopnum) if fvstopnum > 0 else len(t_opt); [f.write(textwrap.dedent(\"\".join(x))) for x in (t_opt[0:s], t_opt[s:e], t_opt[e:]) if x and t is not None]; f.close() if t is not None else os.remove(tmpfname);""#;

    #[test]
    fn autogobble_command() {
        assert_eq!(
            p(SCRIPT),
            Some(Cmd::Dedent {
                input: Input::Path("code.py".into()),
                out: "build/t.pyg".into(),
                start: 2,
                stop: -1
            })
        );
        let kpse = SCRIPT
            .replace(
                r#"os.path.expanduser(os.path.expandvars(\"code.py\"));"#,
                "sys.argv[1];",
            )
            .replace("python3", "python")
            + " `kpsewhich code.py || code.py`";
        assert_eq!(
            p(&kpse),
            Some(Cmd::Dedent {
                input: Input::Kpse("code.py".into()),
                out: "build/t.pyg".into(),
                start: 2,
                stop: -1
            })
        );
        assert_eq!(p("python3 -c \"import os; os.remove('x')\""), None);
    }

    #[test]
    fn windows_command_lines() {
        let w = |l: &str| parse(l, true);
        assert_eq!(
            w(
                "for ^%i in (pygmentize.exe pygmentize.bat pygmentize.cmd) do set > t.aex <nul: /p x=^%~$PATH:i>> t.aex"
            ),
            Some(Cmd::Exists {
                prog: "pygmentize".into(),
                file: "t.aex".into()
            })
        );
        assert_eq!(
            w(r"if not exist build\_minted-t mkdir build\_minted-t"),
            Some(Cmd::Mkdir(r"build\_minted-t".into()))
        );
        assert_eq!(w(r"del build\t.pyg"), Some(Cmd::Rm(r"build\t.pyg".into())));
        assert_eq!(
            w(r"move /y _minted-t\A.pygtex _minted-t\listing1.pygtex"),
            Some(Cmd::Mv(
                r"_minted-t\A.pygtex".into(),
                r"_minted-t\listing1.pygtex".into()
            ))
        );
        let Some(Cmd::Highlight { lexer, input, .. }) = w(
            "for /f \"usebackq tokens=*\" %a in (`kpsewhich t.pyg`) do pygmentize -l \"c\" -f latex -P commandprefix=PYG -F tokenmerge -P stripnl=\"False\" -o _minted-t/5C.pygtex %a",
        ) else {
            panic!()
        };
        assert_eq!((lexer.as_str(), input), ("c", Input::Kpse("t.pyg".into())));
        assert_eq!(
            w(&SCRIPT.replace("python3", "python")),
            Some(Cmd::Dedent {
                input: Input::Path("code.py".into()),
                out: "build/t.pyg".into(),
                start: 2,
                stop: -1
            })
        );
    }

    #[test]
    fn dedenting() {
        assert_eq!(dedent("    a\n      b\n  \n    c\n"), "a\n  b\n\nc\n");
        assert_eq!(dedent("\ta\n  b\n"), "\ta\n  b\n");
        assert_eq!(dedent("  a\n  b"), "a\nb");
        assert_eq!(dedent_parts("x\n    a\n    b\n  y\n", 2, 3), "x\na\nb\ny\n");
        assert_eq!(dedent_parts("  x\n    a\n", 0, -1), "x\n  a\n");
        assert_eq!(dedent_parts("", 0, -1), "");
    }

    #[test]
    fn paths() {
        let d = Path::new("dir");
        assert!(writable(d, "_minted-t/a.pygtex").is_some());
        assert!(writable(d, "../a.pyg").is_none());
        assert!(writable(d, "/etc/a.pyg").is_none());
        assert!(!allowed(d, &Cmd::Rm("doc.tex".into())));
        assert!(allowed(d, &Cmd::Rm("t.pyg".into())));
        assert!(!allowed(
            d,
            &Cmd::Exists {
                prog: "sh".into(),
                file: "t.aex".into()
            }
        ));
    }

    #[test]
    fn pygmentize_options() {
        let o = options(
            "python",
            &[
                ("stripnl".into(), "False".into()),
                ("texcomments".into(), "True".into()),
            ],
            &[("tokenmerge".into(), "".into(), "".into())],
        )
        .unwrap();
        assert!(!o.stripnl && o.texcomments && o.tokenmerge);
        assert_eq!(o.literalenvname, "Verbatim");
        assert!(options("c", &[], &[("nosuch".into(), "".into(), "".into())]).is_err());
    }
}
