//! minted's latexminted, in process.
//!
//! minted (version 3) highlights code with Pygments through its program
//! `latexminted`, run by the shell escape (allowed in restricted mode:
//! TeX Live lists it in `shell_escape_commands`). retex runs its
//! commands in process, with retex-highlight's lexers, so that minted
//! works without Python, without `-shell-escape`, and in the browser;
//! `RETEX_MINTED=external` runs the installed program instead.
//!
//! What follows was observed, running lualatex with a latexminted that
//! records its arguments and files. minted writes the request to
//! `_MD5.data.minted` (MD5 is the job's hash) and runs
//! `latexminted COMMAND --timestamp TIME MD5`, in the directory of the
//! job's output (`TEXMF_OUTPUT_DIRECTORY`, else the current one):
//!
//! - `config` writes `_MD5.config.minted`, which minted inputs: the
//!   program's version and the cache directory. `cleanconfig` removes
//!   it.
//! - `batch` does the requests of a list: `styledef` writes the style's
//!   macros to `CACHE/STYLE.style.minted` and `highlight` the code
//!   (`code`, else the file `inputfilepath`) to `CACHE/HASH.highlight.minted`,
//!   with the options `pyopt.*`; the files of the job are listed in
//!   `CACHE/_MD5.index.minted`. `highlight` and `styledef` alone do one.
//! - `clean` removes the files of the job's last index that its new list
//!   (`cachefiles`) has not.
//!
//! The data file is removed. Errors go to `_MD5.message.minted`, which
//! minted inputs, as `\minted@error` calls in `\minted@exec@error`, with
//! the place in the document (`./job:line:`).

use std::path::{Path, PathBuf};

use retex_highlight::Options;

/// The version of latexminted this answers as (the one TeX Live 2026
/// ships, which minted 3.8 requires; minted 3.7 asks for 0.6.0+).
const VERSION: &str = "0.7.0";

pub(crate) fn external() -> bool {
    std::env::var("RETEX_MINTED").is_ok_and(|v| v == "external")
}

/// A value of minted's data files: a string, a list or a dictionary.
#[derive(Debug, Clone, PartialEq)]
enum Value {
    Str(String),
    List(Vec<Value>),
    Dict(Vec<(String, Value)>),
}

impl Value {
    fn get(&self, key: &str) -> Option<&str> {
        match self {
            Value::Dict(d) => d.iter().find(|(k, _)| k == key).and_then(|(_, v)| match v {
                Value::Str(s) => Some(s.as_str()),
                _ => None,
            }),
            _ => None,
        }
    }

    fn get_or<'a>(&'a self, key: &str, default: &'a str) -> &'a str {
        self.get(key).unwrap_or(default)
    }
}

/// Parses the data files minted writes (its latex2pydata format): Python
/// literals of strings (`"..."`, or `"""\` and lines up to `"""`, with
/// `\\` and `\"`), lists and dictionaries, commas after the last
/// element allowed.
fn parse(s: &str) -> Result<Value, String> {
    let mut p = Parser { s, pos: 0 };
    let v = p.value()?;
    p.ws();
    if p.pos < s.len() {
        return Err(format!("unexpected text at byte {}", p.pos));
    }
    Ok(v)
}

struct Parser<'a> {
    s: &'a str,
    pos: usize,
}

impl Parser<'_> {
    fn ws(&mut self) {
        let rest = &self.s[self.pos..];
        self.pos += rest.len() - rest.trim_start().len();
    }

    fn eat(&mut self, t: &str) -> bool {
        self.ws();
        if self.s[self.pos..].starts_with(t) {
            self.pos += t.len();
            true
        } else {
            false
        }
    }

    fn value(&mut self) -> Result<Value, String> {
        if self.eat("[") {
            let mut items = Vec::new();
            loop {
                if self.eat("]") {
                    break;
                }
                items.push(self.value()?);
                if !self.eat(",") {
                    if self.eat("]") {
                        break;
                    }
                    return Err(format!("expected , or ] at byte {}", self.pos));
                }
            }
            Ok(Value::List(items))
        } else if self.eat("{") {
            let mut items = Vec::new();
            loop {
                if self.eat("}") {
                    break;
                }
                let k = self.string()?;
                if !self.eat(":") {
                    return Err(format!("expected : at byte {}", self.pos));
                }
                items.push((k, self.value()?));
                if !self.eat(",") {
                    if self.eat("}") {
                        break;
                    }
                    return Err(format!("expected , or }} at byte {}", self.pos));
                }
            }
            Ok(Value::Dict(items))
        } else {
            self.string().map(Value::Str)
        }
    }

    fn string(&mut self) -> Result<String, String> {
        self.ws();
        let end = if self.eat("\"\"\"") {
            "\"\"\""
        } else if self.eat("\"") {
            "\""
        } else {
            return Err(format!("expected a string at byte {}", self.pos));
        };
        let mut out = String::new();
        let mut chars = self.s[self.pos..].char_indices();
        while let Some((i, c)) = chars.next() {
            if self.s[self.pos + i..].starts_with(end) {
                self.pos += i + end.len();
                return Ok(out);
            }
            if c == '\\' {
                match chars.next() {
                    Some((_, '\n')) => {}
                    Some((_, 'n')) => out.push('\n'),
                    Some((_, 't')) => out.push('\t'),
                    Some((_, e)) => out.push(e),
                    None => break,
                }
            } else {
                out.push(c);
            }
        }
        Err("unterminated string".to_owned())
    }
}

/// The macros of a minted message file: `\minted@error{...}` lines.
fn message_file(errors: &[String]) -> String {
    let mut s = String::from("\\def\\minted@exec@error{%\n");
    for e in errors {
        s.push_str(&format!("  \\minted@error{{^^J => {e}}}%\n"));
    }
    s.push_str("}%\n");
    s
}

/// The place of a request, for its messages: `\detokenize{./job:3:}`.
fn place(req: &Value) -> String {
    let file = match req.get("currentfile") {
        Some(f) if !f.is_empty() => format!("{}{f}", req.get_or("currentfilepath", "")),
        _ => req.get_or("jobname", "").to_owned(),
    };
    let file = if file.starts_with('/') || file.starts_with("./") {
        file
    } else {
        format!("./{file}")
    };
    format!("\\detokenize{{{file}:{}:}}", req.get_or("inputlineno", "0"))
}

/// The cache directory of a request (`cachepath`, `_minted/`).
fn cache_dir(dir: &Path, req: &Value) -> PathBuf {
    dir.join(req.get_or("cachepath", "_minted/"))
}

/// One `highlight` or `styledef` request: the cache file it wrote.
fn request(dir: &Path, req: &Value) -> Result<Option<String>, String> {
    let cache = cache_dir(dir, req);
    let write = |name: &str, text: &str| {
        std::fs::create_dir_all(&cache)
            .and_then(|_| std::fs::write(cache.join(name), text))
            .map_err(|e| format!("cannot write {name}: {}", detok(&e.to_string())))
    };
    match req.get("command") {
        Some("styledef") => {
            let style = req.get_or("style", "default");
            let name = req.get_or("styledeffilename", "");
            let Some(defs) = retex_highlight::style_defs(style, req.get_or("commandprefix", "PYG"))
            else {
                return Err(format!("Pygments style {} is unknown", detok_q(style)));
            };
            write(name, &defs)?;
            Ok(Some(name.to_owned()))
        }
        Some("highlight") => {
            let mut opts = Options::default();
            if let Value::Dict(d) = req {
                for (k, v) in d {
                    if let (Some(k), Value::Str(v)) = (k.strip_prefix("pyopt."), v) {
                        opts.set(k, v).map_err(|e| e.to_string())?;
                    }
                }
            }
            // In batch mode minted keeps the code of a temporary file in
            // `code`: the file itself (tcolorbox's `\jobname.listing`)
            // holds the last listing by the time the batch runs (#96).
            let code = match (req.get("code"), req.get("inputfilepath")) {
                (Some(code), _) => code.to_owned(),
                (None, Some(path)) => {
                    let p = Path::new(path);
                    // Relative to the document's directory, else to the
                    // output's, else in the TeX tree, as latexminted
                    // finds it with kpsewhich (farbe's manual shows
                    // farbe.lua).
                    let found = if p.is_file() {
                        Some(p.to_owned())
                    } else if p.is_relative() && dir.join(p).is_file() {
                        Some(dir.join(p))
                    } else {
                        kpse_find(path)
                    };
                    let Some(found) = found else {
                        return Err(format!(
                            "Cannot locate file {} (kpsewhich failed)",
                            detok_q(path)
                        ));
                    };
                    std::fs::read(&found)
                        .map(|d| String::from_utf8_lossy(&d).into_owned())
                        .map_err(|_| format!("Cannot read file {}", detok_q(path)))?
                }
                (None, None) => String::new(),
            };
            let mut out = retex_highlight::highlight(&code, &opts).map_err(|e| match e {
                retex_highlight::Error::UnknownLexer(l) => unknown_lexer(&l),
                e => e.to_string(),
            })?;
            // Code in a language retex has no lexer for is typeset as it
            // is, with a warning each time it is (the file is cached).
            if !retex_highlight::has_lexer(&opts.lexer) {
                out.insert_str(0, &no_lexer_warning(&opts.lexer, "latexminted"));
            }
            let name = req.get_or("highlightfilename", "");
            write(name, &out)?;
            Ok(Some(name.to_owned()))
        }
        Some(c) => Err(format!("unknown command {}", detok_q(c))),
        None => Err("request without a command".to_owned()),
    }
}

/// The warning of code in language `lexer`, which Pygments has and
/// retex has no lexer for, at the start of the file minted inputs:
/// `program` is what `RETEX_MINTED=external` runs.
pub(crate) fn no_lexer_warning(lexer: &str, program: &str) -> String {
    let lexer: String = lexer
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || "+-_#.".contains(*c))
        .collect();
    format!(
        "\\PackageWarningNoLine{{minted}}{{retex has no lexer for {lexer}:\\MessageBreak the code is not highlighted\\MessageBreak (RETEX_MINTED=external runs {program}).\\MessageBreak Ask for it: open an issue \\detokenize{{\"minted lexer: {lexer}\"}}\\MessageBreak at {}}}%\n",
        crate::ISSUES
    )
}

/// The message of an unknown lexer `l`, with the name of retex's it
/// looks like a typo of.
pub(crate) fn unknown_lexer(l: &str) -> String {
    match typo_of(l) {
        Some(s) => format!(
            "Pygments lexer {} is unknown; did you mean {}?",
            detok_q(l),
            detok_q(s)
        ),
        None => format!("Pygments lexer {} is unknown", detok_q(l)),
    }
}

/// The name of a lexer retex has that `name` (no Pygments lexer's) looks
/// like a typo of: the closest, one edit away (two for longer names).
/// File `name` in the TeX tree: a Lua file where `require` looks, any
/// other where `\\input` does (kpsewhich picks the format by suffix).
pub(crate) fn kpse_find(name: &str) -> Option<PathBuf> {
    use retex_kpath::{FileFormat, Kpathsea};
    thread_local! {
        static KPSE: std::cell::RefCell<Option<Kpathsea>> = const { std::cell::RefCell::new(None) };
    }
    KPSE.with(|k| {
        let mut k = k.borrow_mut();
        if k.is_none() {
            let mut kopts = retex_kpath::Options::lualatex();
            kopts.cache_dir = Some(crate::cache_dir().join("kpse"));
            *k = Kpathsea::new(kopts).ok().map(|mut k| {
                crate::texlive::install_hook(&mut k);
                k
            });
        }
        let format = if name.ends_with(".lua") {
            FileFormat::Lua
        } else {
            FileFormat::Tex
        };
        k.as_mut()?.find_file(name, format)
    })
}

pub(crate) fn typo_of(name: &str) -> Option<&'static str> {
    let name = name.to_lowercase();
    let max = if name.chars().count() <= 4 { 1 } else { 2 };
    retex_highlight::lexer_names()
        .map(|n| (crate::explain::edit_distance(&name, n), n))
        .filter(|(d, _)| *d <= max)
        .min_by_key(|(d, _)| *d)
        .map(|(_, n)| n)
}

fn detok(s: &str) -> String {
    format!("\\detokenize{{{s}}}")
}

pub(crate) fn detok_q(s: &str) -> String {
    format!("\\detokenize{{\"{s}\"}}")
}

/// The cache files `_MD5.index.minted` lists.
fn index_files(path: &Path) -> Vec<String> {
    let Ok(text) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    // `"cachefiles": [ "a", "b" ]`, written by `write_index`.
    let Some((_, list)) = text.split_once("\"cachefiles\"") else {
        return Vec::new();
    };
    list.split('"')
        .skip(1)
        .step_by(2)
        .map(str::to_owned)
        .collect()
}

fn write_index(path: &Path, job: &str, md5: &str, timestamp: &str, files: &[String]) {
    let list: Vec<String> = files.iter().map(|f| format!("    \"{f}\"")).collect();
    let text = format!(
        "{{\n  \"jobname\": \"{job}\",\n  \"md5\": \"{md5}\",\n  \"timestamp\": \"{timestamp}\",\n  \"cachefiles\": [\n{}\n  ]\n}}",
        list.join(",\n")
    );
    let _ = std::fs::write(path, text);
}

/// Runs `latexminted ARGS` in `dir`: its exit status and output.
fn run(dir: &Path, args: &[String]) -> (i32, Vec<u8>) {
    let mut words = args.iter();
    let Some(command) = words.next() else {
        return (2, b"latexminted: a command is needed\n".to_vec());
    };
    let mut timestamp = String::new();
    let mut md5 = String::new();
    while let Some(w) = words.next() {
        if w == "--timestamp" {
            timestamp = words.next().cloned().unwrap_or_default();
        } else if !w.starts_with('-') {
            md5 = w.clone();
        }
    }
    if command == "--version" {
        return (0, format!("latexminted {VERSION} (retex)\n").into_bytes());
    }
    let data_path = dir.join(format!("_{md5}.data.minted"));
    let message_path = dir.join(format!("_{md5}.message.minted"));
    let _ = std::fs::remove_file(&message_path);
    let data = std::fs::read_to_string(&data_path);
    let _ = std::fs::remove_file(&data_path);
    let data = match command.as_str() {
        "cleanconfig" => {
            let _ = std::fs::remove_file(dir.join(format!("_{md5}.config.minted")));
            return (0, Vec::new());
        }
        _ => match data.map_err(|e| e.to_string()).and_then(|d| parse(&d)) {
            Ok(v) => v,
            Err(e) => {
                let _ = std::fs::write(
                    &message_path,
                    message_file(&[format!("latexminted: {}", detok(&e))]),
                );
                return (1, Vec::new());
            }
        },
    };
    let mut errors = Vec::new();
    match command.as_str() {
        "config" => {
            let ts = data.get_or("timestamp", &timestamp);
            let mut cache = data.get_or("cachedir", "_minted").to_owned();
            if !cache.ends_with('/') {
                cache.push('/');
            }
            let text = format!(
                "\\xdef\\minted@executable@version{{\\detokenize{{{VERSION}}}}}%\n\
                 \\xdef\\minted@executable@timestamp{{\\detokenize{{{timestamp}}}}}%\n\
                 \\xdef\\minted@config@timestamp{{\\detokenize{{{ts}}}}}%\n\
                 \\xdef\\minted@config@cachepath{{\\detokenize{{{cache}}}}}%"
            );
            if let Err(e) = std::fs::write(dir.join(format!("_{md5}.config.minted")), text) {
                return (1, format!("latexminted: {e}\n").into_bytes());
            }
        }
        "batch" | "highlight" | "styledef" => {
            let reqs = match &data {
                Value::List(l) => l.as_slice(),
                v => std::slice::from_ref(v),
            };
            let mut written = Vec::new();
            for req in reqs {
                match request(dir, req) {
                    Ok(f) => written.extend(f),
                    Err(e) => errors.push(format!("{} {e}", place(req))),
                }
            }
            if let Some(first) = reqs.first() {
                let index = format!("_{md5}.index.minted");
                let path = cache_dir(dir, first).join(&index);
                let mut files = index_files(&path);
                files.extend(written);
                files.push(index);
                files.sort();
                files.dedup();
                write_index(&path, first.get_or("jobname", ""), &md5, &timestamp, &files);
            }
        }
        "clean" => {
            let keep = match parse(data.get_or("cachefiles", "[]")) {
                Ok(Value::List(l)) => l
                    .into_iter()
                    .filter_map(|v| match v {
                        Value::Str(s) => Some(s),
                        _ => None,
                    })
                    .collect::<Vec<_>>(),
                _ => Vec::new(),
            };
            let cache = cache_dir(dir, &data);
            let index = format!("_{md5}.index.minted");
            let old = index_files(&cache.join(&index));
            let mut removed = false;
            for f in &old {
                if *f != index && !keep.contains(f) && !f.contains('/') {
                    removed |= std::fs::remove_file(cache.join(f)).is_ok();
                }
            }
            if removed {
                let mut files = keep;
                files.push(index.clone());
                files.sort();
                files.dedup();
                write_index(
                    &cache.join(&index),
                    data.get_or("jobname", ""),
                    &md5,
                    &timestamp,
                    &files,
                );
            }
        }
        c => errors.push(format!("latexminted: unknown command {}", detok_q(c))),
    }
    if errors.is_empty() {
        return (0, Vec::new());
    }
    let _ = std::fs::write(&message_path, message_file(&errors));
    (1, Vec::new())
}

/// Runs the command line `cmd` in process if it is latexminted's (see
/// [`crate::command_hook`]).
pub fn command(c: &retex_lua::Command) -> Option<(i32, Vec<u8>)> {
    if external() || !c.permitted {
        return None;
    }
    let (dir, dry) = (c.dir, c.dry);
    let words = crate::index::shell_words(c.line)?;
    let (prog, args) = words.split_first()?;
    if Path::new(prog).file_name()? != "latexminted" {
        return None;
    }
    if dry {
        return Some((0, Vec::new()));
    }
    Some(run(dir, args))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typos() {
        assert_eq!(typo_of("pyhton"), Some("python"));
        assert_eq!(typo_of("Rustt"), Some("rust"));
        assert_eq!(typo_of("javascirpt"), Some("javascript"));
        assert_eq!(typo_of("nosuchlang"), None);
        assert_eq!(typo_of("zz"), None);
    }

    #[test]
    fn data_files() {
        let v = parse(
            "[\n{\n\"command\": \"highlight\",\n\"code\":\n\"\"\"\\\nx = \\\"a\\\\tb\\\"\n\"\"\",\n\"pyopt.lexer\": \"python\",\n},\n]\n",
        )
        .unwrap();
        let Value::List(l) = &v else { panic!() };
        assert_eq!(l[0].get("code"), Some("x = \"a\\tb\"\n"));
        assert_eq!(l[0].get("pyopt.lexer"), Some("python"));
        let v = parse("{\n\"command\": \"config\",\n\"cachedir\": \"_minted\",\n}\n").unwrap();
        assert_eq!(v.get("cachedir"), Some("_minted"));
        let v = parse("[\n\\\"a.minted\\\",\n]").map(|_| ());
        assert!(v.is_err());
        assert_eq!(
            parse("[\n\"a.minted\",\n\"b.minted\",\n]\n").unwrap(),
            Value::List(vec![
                Value::Str("a.minted".into()),
                Value::Str("b.minted".into())
            ])
        );
    }

    #[test]
    fn a_run() {
        let dir = std::env::temp_dir().join(format!("retex-minted-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let args = |c: &str| {
            vec![
                c.to_owned(),
                "--timestamp".into(),
                "20261101".into(),
                "ABC".into(),
            ]
        };
        std::fs::write(
            dir.join("_ABC.data.minted"),
            "{\n\"command\": \"config\",\n\"jobname\": \"t\",\n\"timestamp\": \"20261101\",\n\"cachedir\": \"_minted\",\n}\n",
        )
        .unwrap();
        assert_eq!(run(&dir, &args("config")).0, 0);
        let config = std::fs::read_to_string(dir.join("_ABC.config.minted")).unwrap();
        assert!(config.ends_with("\\xdef\\minted@config@cachepath{\\detokenize{_minted/}}%"));
        assert!(!dir.join("_ABC.data.minted").exists());
        std::fs::write(
            dir.join("_ABC.data.minted"),
            "[\n{\n\"command\": \"styledef\",\n\"cachepath\": \"_minted/\",\n\"styledeffilename\": \"default.style.minted\",\n\"style\": \"default\",\n\"commandprefix\": \"PYG\",\n},\n{\n\"command\": \"highlight\",\n\"code\":\n\"\"\"\\\nx\n\"\"\",\n\"pyopt.lexer\": \"text\",\n\"jobname\": \"t\",\n\"cachepath\": \"_minted/\",\n\"highlightfilename\": \"H.highlight.minted\",\n},\n{\n\"command\": \"highlight\",\n\"inputfilepath\": \"t.listing\",\n\"code\":\n\"\"\"\\\nfirst\n\"\"\",\n\"pyopt.lexer\": \"text\",\n\"jobname\": \"t\",\n\"cachepath\": \"_minted/\",\n\"highlightfilename\": \"J.highlight.minted\",\n},\n{\n\"command\": \"highlight\",\n\"code\": \"y\",\n\"pyopt.lexer\": \"nosuch\",\n\"jobname\": \"t\",\n\"inputlineno\": \"10\",\n\"highlightfilename\": \"I.highlight.minted\",\n},\n]\n",
        )
        .unwrap();
        // tcolorbox's listing file holds the last listing by now (#96).
        std::fs::write(dir.join("t.listing"), "last\n").unwrap();
        assert_eq!(run(&dir, &args("batch")).0, 1);
        assert_eq!(
            std::fs::read_to_string(dir.join("_minted/H.highlight.minted")).unwrap(),
            "\\begin{MintedVerbatim}[commandchars=\\\\\\{\\}]\nx\n\\end{MintedVerbatim}\n"
        );
        assert!(dir.join("_minted/default.style.minted").exists());
        assert_eq!(
            std::fs::read_to_string(dir.join("_minted/J.highlight.minted")).unwrap(),
            "\\begin{MintedVerbatim}[commandchars=\\\\\\{\\}]\nfirst\n\\end{MintedVerbatim}\n"
        );
        assert_eq!(
            std::fs::read_to_string(dir.join("_ABC.message.minted")).unwrap(),
            "\\def\\minted@exec@error{%\n  \\minted@error{^^J => \\detokenize{./t:10:} Pygments lexer \\detokenize{\"nosuch\"} is unknown}%\n}%\n"
        );
        let index = std::fs::read_to_string(dir.join("_minted/_ABC.index.minted")).unwrap();
        assert!(index.contains(
            "\"H.highlight.minted\",\n    \"J.highlight.minted\",\n    \"_ABC.index.minted\",\n    \"default.style.minted\""
        ));
        std::fs::write(
            dir.join("_ABC.data.minted"),
            "{\n\"command\": \"clean\",\n\"jobname\": \"t\",\n\"cachepath\": \"_minted/\",\n\"cachefiles\":\n\"\"\"\\\n[\n\\\"default.style.minted\\\",\n]\n\"\"\",\n}\n",
        )
        .unwrap();
        assert_eq!(run(&dir, &args("clean")).0, 0);
        assert!(!dir.join("_minted/H.highlight.minted").exists());
        assert!(dir.join("_minted/default.style.minted").exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
