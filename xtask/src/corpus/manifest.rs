//! The corpus manifest, `corpus/manifest.toml`.
//!
//! The file is a small subset of TOML, read without a TOML crate: a list of
//! `[[entry]]` tables whose values are basic strings (`"..."`, with `\"`,
//! `\\`, `\n` and `\t` escapes), integers, or one-line arrays of strings.
//! `#` starts a comment outside strings. Unknown keys are errors, so a typo
//! does not silently drop a field.

use std::fs;
use std::path::Path;

use crate::util::{Result, wildcard_match};

/// One corpus document.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Entry {
    /// Unique name: `[A-Za-z0-9._+-]`, e.g. `1706.03762v7` or `siunitx`.
    pub name: String,
    /// Where the archive comes from (see [`Source`]).
    pub source: String,
    /// SHA-256 of the downloaded archive.
    pub sha256: String,
    /// The main file, relative to the archive's root.
    pub main: String,
    /// Free-form tags (class, notable packages, field, size).
    pub tags: Vec<String>,
    /// Title, for people reading the manifest.
    pub title: Option<String>,
    /// Why the entry is left out of runs (it fails with lualatex, say).
    pub exclude: Option<String>,
    /// Limit of each engine run in seconds, instead of the default.
    pub timeout: Option<u64>,
    /// The reference engine, when not lualatex: `pdflatex` for documents
    /// written for pdfTeX, compared with retex's `--compat=pdflatex`.
    pub engine: Option<String>,
    /// Jobs each engine runs before the document, `JOB=CODE` (see
    /// [`crate::oracle::Compile::prepare`]).
    pub prepare: Vec<String>,
    /// TeX code run before the document by both engines (`corpus run
    /// --prelude`), not in the manifest.
    pub prelude: Option<String>,
    /// More archives, `SOURCE@SHA256`, whose files are put next to the main
    /// file (a package manual that reads its `.dtx`, which is in the
    /// `.source` archive while the manual is in the `.doc` one).
    pub also: Vec<String>,
    /// Options both engines get before the document (`-shell-escape` for
    /// a trusted document that lists a directory through the shell).
    pub args: Vec<String>,
}

/// Where an archive is downloaded from.
#[derive(Clone, Debug, PartialEq)]
pub enum Source {
    /// `arxiv:ID` (with version): the source of an arXiv paper.
    Arxiv(String),
    /// `texlive:PKG.doc` or `texlive:PKG.source`: an archive of the frozen
    /// TeX Live 2025 repository (`tlnet-final`).
    TexLive(String),
    /// `url:URL`: any other archive.
    Url(String),
}

impl Source {
    /// Parses `kind:value`.
    pub fn parse(s: &str) -> Result<Source> {
        let (kind, value) = s
            .split_once(':')
            .ok_or_else(|| format!("source `{s}`: expected arxiv:, texlive: or url:"))?;
        match kind {
            "arxiv" => {
                if !has_version(value) {
                    return Err(format!(
                        "source `{s}`: the arXiv id needs a version (v1, v2, ...)"
                    ));
                }
                Ok(Source::Arxiv(value.to_string()))
            }
            "texlive" => Ok(Source::TexLive(value.to_string())),
            "url" => Ok(Source::Url(value.to_string())),
            _ => Err(format!("source `{s}`: unknown kind `{kind}`")),
        }
    }

    /// The download URL.
    pub fn url(&self) -> String {
        match self {
            Source::Arxiv(id) => format!("https://arxiv.org/e-print/{id}"),
            Source::TexLive(name) => {
                let base = std::env::var("RETEX_CORPUS_TLNET").unwrap_or_else(|_| {
                    "https://ftp.math.utah.edu/pub/tex/historic/systems/texlive/2025/tlnet-final"
                        .into()
                });
                format!("{}/archive/{name}.tar.xz", base.trim_end_matches('/'))
            }
            Source::Url(u) => u.clone(),
        }
    }

    /// A file-system-safe key: entries with the same source share the
    /// download and the unpacked tree.
    pub fn key(&self) -> String {
        let raw = match self {
            Source::Arxiv(id) => format!("arxiv-{id}"),
            Source::TexLive(n) => format!("texlive-{n}"),
            Source::Url(u) => format!("url-{u}"),
        };
        sanitize(&raw)
    }
}

/// Whether an arXiv id ends with a version (`2101.00001v2`).
pub fn has_version(id: &str) -> bool {
    id.rsplit_once('v').is_some_and(|(head, v)| {
        !head.is_empty() && !v.is_empty() && v.bytes().all(|b| b.is_ascii_digit())
    })
}

/// Replaces characters outside `[A-Za-z0-9._+-]` by `-`.
pub fn sanitize(s: &str) -> String {
    s.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || "._+-".contains(c) {
                c
            } else {
                '-'
            }
        })
        .collect()
}

impl Entry {
    /// The parsed source.
    pub fn source(&self) -> Result<Source> {
        Source::parse(&self.source)
    }

    /// The archives of `also`, with their SHA-256.
    pub fn also_sources(&self) -> Result<Vec<(Source, String)>> {
        self.also
            .iter()
            .map(|a| {
                let (source, sha256) = a
                    .rsplit_once('@')
                    .ok_or_else(|| format!("also `{a}`: expected SOURCE@SHA256"))?;
                Ok((Source::parse(source)?, sha256.to_string()))
            })
            .collect()
    }

    /// Whether the entry has every tag of `tags` (each a wildcard pattern).
    pub fn has_tags(&self, tags: &[String]) -> bool {
        tags.iter()
            .all(|t| self.tags.iter().any(|have| wildcard_match(t, have)))
    }

    /// The entry in manifest syntax, ending with a newline.
    pub fn to_toml(&self) -> String {
        let mut s = String::from("[[entry]]\n");
        let mut field = |k: &str, v: &str| s.push_str(&format!("{k} = {}\n", quote(v)));
        field("name", &self.name);
        if let Some(t) = &self.title {
            field("title", t);
        }
        field("source", &self.source);
        field("sha256", &self.sha256);
        field("main", &self.main);
        if let Some(x) = &self.exclude {
            field("exclude", x);
        }
        if let Some(t) = self.timeout {
            s.push_str(&format!("timeout = {t}\n"));
        }
        if let Some(e) = &self.engine {
            s.push_str(&format!("engine = {}\n", quote(e)));
        }
        if !self.also.is_empty() {
            let also: Vec<String> = self.also.iter().map(|a| quote(a)).collect();
            s.push_str(&format!("also = [{}]\n", also.join(", ")));
        }
        if !self.args.is_empty() {
            let args: Vec<String> = self.args.iter().map(|a| quote(a)).collect();
            s.push_str(&format!("args = [{}]\n", args.join(", ")));
        }
        let tags: Vec<String> = self.tags.iter().map(|t| quote(t)).collect();
        s.push_str(&format!("tags = [{}]\n", tags.join(", ")));
        if !self.prepare.is_empty() {
            let jobs: Vec<String> = self.prepare.iter().map(|j| quote(j)).collect();
            s.push_str(&format!("prepare = [{}]\n", jobs.join(", ")));
        }
        s
    }
}

fn quote(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// A value of the TOML subset.
enum Value {
    Str(String),
    Int(u64),
    List(Vec<String>),
}

/// Reads a basic string starting after its opening quote; returns the
/// string and the rest of the line after the closing quote.
fn parse_string(s: &str) -> Option<(String, &str)> {
    let mut out = String::new();
    let mut chars = s.char_indices();
    while let Some((i, c)) = chars.next() {
        match c {
            '"' => return Some((out, &s[i + 1..])),
            '\\' => match chars.next()?.1 {
                '"' => out.push('"'),
                '\\' => out.push('\\'),
                'n' => out.push('\n'),
                't' => out.push('\t'),
                _ => return None,
            },
            c => out.push(c),
        }
    }
    None
}

/// Checks that only a comment follows a value.
fn rest_is_empty(rest: &str) -> bool {
    let rest = rest.trim_start();
    rest.is_empty() || rest.starts_with('#')
}

fn parse_value(v: &str) -> Option<Value> {
    let v = v.trim_start();
    if let Some(s) = v.strip_prefix('"') {
        let (s, rest) = parse_string(s)?;
        return rest_is_empty(rest).then_some(Value::Str(s));
    }
    if let Some(mut s) = v.strip_prefix('[') {
        let mut items = Vec::new();
        loop {
            s = s.trim_start();
            if let Some(rest) = s.strip_prefix(']') {
                return rest_is_empty(rest).then_some(Value::List(items));
            }
            let (item, rest) = parse_string(s.strip_prefix('"')?)?;
            items.push(item);
            s = rest.trim_start();
            if let Some(rest) = s.strip_prefix(',') {
                s = rest;
            } else if !s.starts_with(']') {
                return None;
            }
        }
    }
    let end = v.find('#').unwrap_or(v.len());
    v[..end].trim().parse().ok().map(Value::Int)
}

/// Parses the manifest text.
pub fn parse(text: &str) -> Result<Vec<Entry>> {
    let entries = parse_unvalidated(text)?;
    validate(&entries)?;
    Ok(entries)
}

fn parse_unvalidated(text: &str) -> Result<Vec<Entry>> {
    let mut entries: Vec<Entry> = Vec::new();
    for (n, line) in text.lines().enumerate() {
        let n = n + 1;
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line == "[[entry]]" {
            entries.push(Entry::default());
            continue;
        }
        let err = |m: &str| format!("manifest line {n}: {m}");
        let (key, value) = line
            .split_once('=')
            .ok_or_else(|| err("expected key = value"))?;
        let key = key.trim();
        let entry = entries
            .last_mut()
            .ok_or_else(|| err("field outside an [[entry]]"))?;
        let value = parse_value(value).ok_or_else(|| err("malformed value"))?;
        match (key, value) {
            ("name", Value::Str(s)) => entry.name = s,
            ("source", Value::Str(s)) => entry.source = s,
            ("sha256", Value::Str(s)) => entry.sha256 = s,
            ("main", Value::Str(s)) => entry.main = s,
            ("title", Value::Str(s)) => entry.title = Some(s),
            ("exclude", Value::Str(s)) => entry.exclude = Some(s),
            ("timeout", Value::Int(t)) => entry.timeout = Some(t),
            ("engine", Value::Str(s)) => entry.engine = Some(s),
            ("tags", Value::List(l)) => entry.tags = l,
            ("prepare", Value::List(l)) => entry.prepare = l,
            ("also", Value::List(l)) => entry.also = l,
            ("args", Value::List(l)) => entry.args = l,
            (k, _) => return Err(err(&format!("unknown key or wrong type: `{k}`"))),
        }
    }
    Ok(entries)
}

fn validate(entries: &[Entry]) -> Result<()> {
    let mut names = std::collections::HashSet::new();
    let mut hashes = std::collections::HashMap::new();
    for e in entries {
        let what = if e.name.is_empty() {
            "an entry".to_string()
        } else {
            format!("entry `{}`", e.name)
        };
        if e.name.is_empty() || e.source.is_empty() || e.main.is_empty() {
            return Err(format!("{what}: name, source and main are required"));
        }
        if sanitize(&e.name) != e.name {
            return Err(format!("{what}: names use only A-Z a-z 0-9 . _ + -"));
        }
        if !names.insert(e.name.as_str()) {
            return Err(format!("{what}: duplicate name"));
        }
        if e.engine.as_deref().is_some_and(|x| x != "pdflatex") {
            return Err(format!("{what}: engine is pdflatex or absent (lualatex)"));
        }
        if e.sha256.len() != 64 || !e.sha256.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(format!("{what}: sha256 must be 64 hexadecimal digits"));
        }
        if Path::new(&e.main).is_absolute() || e.main.split('/').any(|c| c == "..") {
            return Err(format!(
                "{what}: main must be a relative path inside the archive"
            ));
        }
        e.source()?;
        for (_, sha256) in e.also_sources()? {
            if sha256.len() != 64 || !sha256.bytes().all(|b| b.is_ascii_hexdigit()) {
                return Err(format!(
                    "{what}: also: sha256 must be 64 hexadecimal digits"
                ));
            }
        }
        if let Some(other) = hashes.insert(e.source.as_str(), e.sha256.as_str())
            && other != e.sha256
        {
            return Err(format!(
                "{what}: another entry gives {} a different sha256",
                e.source
            ));
        }
    }
    Ok(())
}

/// Reads and parses the manifest file.
pub fn read(path: &Path) -> Result<Vec<Entry>> {
    let text = fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    parse(&text).map_err(|e| format!("{}: {e}", path.display()))
}

/// Appends entries to the manifest file (its comments and layout are kept).
/// The result is checked first, then the new text is written in one
/// append, so that concurrent `add` commands do not lose each other's
/// entries.
pub fn append(path: &Path, entries: &[Entry]) -> Result<()> {
    use std::io::Write;
    let old = fs::read_to_string(path).unwrap_or_default();
    let mut new = String::new();
    for e in entries {
        new.push('\n');
        new.push_str(&e.to_toml());
    }
    parse(&format!("{old}{new}"))?;
    let mut f = fs::OpenOptions::new()
        .append(true)
        .create(true)
        .open(path)
        .map_err(|e| format!("{}: {e}", path.display()))?;
    f.write_all(new.as_bytes())
        .map_err(|e| format!("{}: {e}", path.display()))
}

/// Rewrites the entry named `name` in the manifest file with `change`
/// applied. The rest of the file is kept; comments inside that entry's
/// block are lost.
pub fn update(path: &Path, name: &str, change: impl FnOnce(&mut Entry)) -> Result<()> {
    let text = fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let lines: Vec<&str> = text.lines().collect();
    let starts: Vec<usize> = lines
        .iter()
        .enumerate()
        .filter(|(_, l)| l.trim() == "[[entry]]")
        .map(|(i, _)| i)
        .collect();
    for (k, &start) in starts.iter().enumerate() {
        let end = starts.get(k + 1).copied().unwrap_or(lines.len());
        // The block, without the blank lines and comments before the next.
        let mut last = end;
        while last > start + 1 && {
            let l = lines[last - 1].trim();
            l.is_empty() || l.starts_with('#')
        } {
            last -= 1;
        }
        let block = lines[start..last].join("\n");
        let mut entries = parse_unvalidated(&block)?;
        let Some(entry) = entries.first_mut().filter(|e| e.name == name) else {
            continue;
        };
        change(entry);
        let mut out = String::new();
        for l in &lines[..start] {
            out.push_str(l);
            out.push('\n');
        }
        out.push_str(&entry.to_toml());
        for l in &lines[last..] {
            out.push_str(l);
            out.push('\n');
        }
        parse(&out)?;
        return fs::write(path, out).map_err(|e| format!("{}: {e}", path.display()));
    }
    Err(format!("{}: no entry named `{name}`", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    const HASH: &str = "0000000000000000000000000000000000000000000000000000000000000001";

    #[test]
    fn roundtrip() {
        let e = Entry {
            name: "2101.00001v2".into(),
            source: "arxiv:2101.00001v2".into(),
            sha256: HASH.into(),
            main: "src/main.tex".into(),
            tags: vec!["tikz".into(), "class:\"x\"".into()],
            title: Some("A \\LaTeX\" paper".into()),
            exclude: Some("lualatex fails".into()),
            timeout: Some(1200),
            engine: Some("pdflatex".into()),
            prepare: vec!["a=\\def\\x{y}\\input{b}".into()],
            prelude: None,
            also: vec![format!("texlive:a.source@{HASH}")],
            args: vec!["-shell-escape".into()],
        };
        let text = format!("# comment\n\n{}", e.to_toml());
        assert_eq!(parse(&text).unwrap(), vec![e]);
    }

    #[test]
    fn comments_and_errors() {
        let text = format!(
            "[[entry]] \nname = \"a\" # c\nsource = \"texlive:a.doc\"\nsha256 = \"{HASH}\"\n\
             main = \"a.tex\"\ntags = [ \"x\" , \"y\", ]\n"
        );
        let e = parse(&text).unwrap();
        assert_eq!(e[0].tags, vec!["x", "y"]);
        assert!(parse(&text.replace("main", "mian")).is_err());
        assert!(parse(&text.replace("a.tex", "../a.tex")).is_err());
        assert!(parse(&format!("{text}{text}")).is_err(), "duplicate name");
        assert!(parse("name = \"a\"").is_err());
    }

    #[test]
    fn update_one_entry() {
        let dir = std::env::temp_dir().join(format!("retex-xtask-manifest-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("m.toml");
        let entry = |name: &str| Entry {
            name: name.into(),
            source: format!("texlive:{name}.doc"),
            sha256: HASH.into(),
            main: "a.tex".into(),
            exclude: Some("fails".into()),
            ..Entry::default()
        };
        fs::write(&path, "# head\n").unwrap();
        append(&path, &[entry("a"), entry("b")]).unwrap();
        update(&path, "a", |e| e.exclude = None).unwrap();
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.starts_with("# head\n"));
        let entries = parse(&text).unwrap();
        assert_eq!(entries[0].exclude, None);
        assert_eq!(entries[1].exclude.as_deref(), Some("fails"));
        assert!(update(&path, "c", |_| ()).is_err());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn sources() {
        assert!(Source::parse("arxiv:2101.00001").is_err());
        assert!(Source::parse("arxiv:math/0601001v1").is_ok());
        assert_eq!(
            Source::parse("arxiv:math/0601001v1").unwrap().key(),
            "arxiv-math-0601001v1"
        );
        assert!(
            Source::parse("texlive:siunitx.source")
                .unwrap()
                .url()
                .ends_with("/archive/siunitx.source.tar.xz")
        );
        assert!(Source::parse("ftp:x").is_err());
    }

    #[test]
    fn tag_filters() {
        let e = Entry {
            tags: vec!["revtex4-2".into(), "tikz".into()],
            ..Entry::default()
        };
        assert!(e.has_tags(&["revtex*".into(), "tikz".into()]));
        assert!(!e.has_tags(&["beamer".into()]));
    }
}
