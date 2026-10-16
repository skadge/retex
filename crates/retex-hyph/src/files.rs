//! Parsers for the files through which TeX Live sets up hyphenation.
//!
//! ## How `lualatex` gets its languages
//!
//! *At format time* (`luatex -ini lualatex.ini`), the LaTeX kernel inputs
//! `hyphen.cfg` (from babel). As the format log shows, it reads
//! `language.dat` and, for LuaTeX, loads **only the first language** into
//! the format: `english` from Knuth's `hyphen.tex`, as `\language0`
//! (`\l@english=\language0`), with its synonyms (`usenglish`, `USenglish`,
//! `american`) as aliases of the same number. `hyphen.tex` is read by TeX
//! itself: `\patterns{...}` and `\hyphenation{...}` with plain catcodes.
//! The kernel then allocates `\l@nohyphenation` (`\language1` in the
//! TeX Live 2025 format) without patterns. LuaTeX writes the pattern and
//! exception *strings* into the format, together with the hj codes, and
//! re-parses them on every run.
//!
//! In that format, language 0 has `\lefthyphenmin=2`, `\righthyphenmin=3`,
//! `\uchyph=1`, `\savinghyphcodes=0`, `\automatichyphenmode=0`, hj codes
//! for letters (`a`→`a`, `A`→`a`, `é`→`é`, …), `\prehyphenchar=45`,
//! `\posthyphenchar=0`, and an unset `\hyphenationmin` (reported as -1).
//!
//! *At run time*, a language package (babel, polyglossia) loads the other
//! languages on demand. They are listed in `language.dat.lua`, a Lua file
//! returning a table keyed by canonical language name; each entry names
//! plain-text UTF-8 files (`hyph-*.pat.txt`, `hyph-*.hyp.txt`) whose whole
//! content is passed to `lang.patterns`/`lang.hyphenation` for a freshly
//! allocated `\language` number (documented in `luatex-hyphen.pdf`,
//! *Documentation*). Languages in `language.dat` but not in
//! `language.dat.lua` would be dumped in the format; an entry with
//! `special = "disabled:<reason>"` is unavailable, and
//! `special = "language0"` marks the language dumped as `\language0`.
//!
//! The installed TeX Live may list only `english`, `dumylang` and
//! `nohyphenation` (Debian's base packages); the per-language pattern
//! packages add entries to both files.
//!
//! This module only parses; finding the files (kpathsea) and running the
//! TeX-level parts belong to the engine.

use crate::Error;

/// An entry of `language.dat`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LanguageDatEntry {
    /// The language name (`english`).
    pub name: String,
    /// The TeX file that loads its patterns (`hyphen.tex`).
    pub file: String,
    /// An optional file with exceptions (third field).
    pub exceptions_file: Option<String>,
    /// Synonyms given on the following `=name` lines.
    pub synonyms: Vec<String>,
}

/// Parses `language.dat`: `%` starts a comment, `name file [exceptions]`
/// defines a language, `=name` adds a synonym to the language before it.
pub fn parse_language_dat(text: &str) -> Result<Vec<LanguageDatEntry>, Error> {
    let mut out: Vec<LanguageDatEntry> = Vec::new();
    for (lineno, line) in text.lines().enumerate() {
        let line = line.split('%').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        if let Some(syn) = line.strip_prefix('=') {
            let syn = syn.split_whitespace().next().unwrap_or("");
            match out.last_mut() {
                Some(e) if !syn.is_empty() => e.synonyms.push(syn.to_owned()),
                _ => {
                    return Err(Error::Parse {
                        what: "language.dat",
                        line: lineno + 1,
                        msg: "synonym without a language".to_owned(),
                    });
                }
            }
            continue;
        }
        let mut fields = line.split_whitespace();
        let name = fields.next().unwrap_or_default();
        let Some(file) = fields.next() else {
            return Err(Error::Parse {
                what: "language.dat",
                line: lineno + 1,
                msg: format!("no file for language {name}"),
            });
        };
        out.push(LanguageDatEntry {
            name: name.to_owned(),
            file: file.to_owned(),
            exceptions_file: fields.next().map(str::to_owned),
            synonyms: Vec::new(),
        });
    }
    Ok(out)
}

/// An entry of `language.dat.lua`.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct LanguageDatLuaEntry {
    /// The canonical name (the table key).
    pub name: String,
    /// `synonyms`.
    pub synonyms: Vec<String>,
    /// `patterns`, split at commas: plain-text pattern files.
    pub patterns: Vec<String>,
    /// `hyphenation`, split at commas: plain-text exception files.
    pub hyphenation: Vec<String>,
    /// `special` (`language0`, `disabled:<reason>`).
    pub special: Option<String>,
    /// `loader`: the TeX file used by 8-bit engines.
    pub loader: Option<String>,
    /// `lefthyphenmin`.
    pub left_hyphen_min: Option<i64>,
    /// `righthyphenmin`.
    pub right_hyphen_min: Option<i64>,
}

/// Parses `language.dat.lua` (a Lua chunk `return { name = { ... }, ... }`)
/// without running Lua. Entries are returned in file order.
pub fn parse_language_dat_lua(text: &str) -> Result<Vec<LanguageDatLuaEntry>, Error> {
    let mut p = lua::Parser::new(text);
    let table = p.chunk()?;
    let lua::Value::Table(fields) = table else {
        return Err(p.error("the chunk does not return a table"));
    };
    let mut out = Vec::new();
    for (key, value) in fields {
        let (Some(lua::Value::Str(name)), lua::Value::Table(f)) = (key, value) else {
            continue;
        };
        let mut e = LanguageDatLuaEntry {
            name,
            ..Default::default()
        };
        for (k, v) in f {
            let Some(lua::Value::Str(k)) = k else {
                continue;
            };
            match (k.as_str(), v) {
                ("synonyms", lua::Value::Table(list)) => {
                    e.synonyms = list
                        .into_iter()
                        .filter_map(|(_, v)| match v {
                            lua::Value::Str(s) => Some(s),
                            _ => None,
                        })
                        .collect();
                }
                ("patterns", lua::Value::Str(s)) => e.patterns = split_list(&s),
                ("hyphenation", lua::Value::Str(s)) => e.hyphenation = split_list(&s),
                ("special", lua::Value::Str(s)) => e.special = Some(s),
                ("loader", lua::Value::Str(s)) => e.loader = Some(s),
                ("lefthyphenmin", lua::Value::Num(n)) => e.left_hyphen_min = Some(n as i64),
                ("righthyphenmin", lua::Value::Num(n)) => e.right_hyphen_min = Some(n as i64),
                _ => {}
            }
        }
        out.push(e);
    }
    Ok(out)
}

fn split_list(s: &str) -> Vec<String> {
    s.split(',')
        .filter(|x| !x.is_empty())
        .map(str::to_owned)
        .collect()
}

/// The `\patterns` and `\hyphenation` arguments of a TeX pattern file such
/// as `hyphen.tex`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TexHyphenation {
    /// The argument of each `\patterns`, in order, comments removed.
    pub patterns: Vec<String>,
    /// The argument of each `\hyphenation`, in order, comments removed.
    pub exceptions: Vec<String>,
}

/// Extracts the `\patterns{...}` and `\hyphenation{...}` arguments from a
/// TeX file, assuming plain TeX catcodes (`%` comments, `{}` groups) and
/// no macros inside the arguments, which holds for `hyphen.tex` and the
/// `hyph-*.tex` files. A comment ends at the end of its line and the line
/// end itself is dropped, as TeX does. Control sequences inside an
/// argument are dropped, as LuaTeX does when it converts it to a string.
pub fn extract_tex_hyphenation(text: &str) -> TexHyphenation {
    let mut out = TexHyphenation::default();
    let chars: Vec<char> = text.chars().collect();
    let mut i = 0;
    let skip_comment = |i: &mut usize| {
        while *i < chars.len() && chars[*i] != '\n' {
            *i += 1;
        }
        *i += 1;
    };
    while i < chars.len() {
        match chars[i] {
            '%' => skip_comment(&mut i),
            '\\' => {
                let start = i + 1;
                let mut j = start;
                while j < chars.len() && chars[j].is_ascii_alphabetic() {
                    j += 1;
                }
                let name: String = chars[start..j].iter().collect();
                i = j.max(start + 1);
                let target = match name.as_str() {
                    "patterns" => Some(&mut out.patterns),
                    "hyphenation" => Some(&mut out.exceptions),
                    _ => None,
                };
                let Some(target) = target else { continue };
                while i < chars.len() && chars[i].is_whitespace() {
                    i += 1;
                }
                if chars.get(i) != Some(&'{') {
                    continue;
                }
                i += 1;
                let mut depth = 1usize;
                let mut arg = String::new();
                while i < chars.len() {
                    match chars[i] {
                        '%' => {
                            skip_comment(&mut i);
                            continue;
                        }
                        '{' => depth += 1,
                        '}' => {
                            depth -= 1;
                            if depth == 0 {
                                i += 1;
                                break;
                            }
                        }
                        '\\' => {
                            i += 1;
                            while i < chars.len() && chars[i].is_ascii_alphabetic() {
                                i += 1;
                            }
                            arg.push(' ');
                            continue;
                        }
                        _ => {}
                    }
                    arg.push(chars[i]);
                    i += 1;
                }
                target.push(arg);
            }
            _ => i += 1,
        }
    }
    out
}

/// A tiny parser for Lua table constructors, enough for `language.dat.lua`.
mod lua {
    use crate::Error;

    /// A Lua value.
    #[derive(Debug, Clone, PartialEq)]
    pub(super) enum Value {
        Str(String),
        Num(f64),
        Bool(bool),
        Nil,
        /// Fields in order; positional fields have no key.
        Table(Vec<(Option<Value>, Value)>),
    }

    pub(super) struct Parser<'s> {
        s: &'s [u8],
        pos: usize,
    }

    impl<'s> Parser<'s> {
        pub(super) fn new(text: &'s str) -> Parser<'s> {
            Parser {
                s: text.as_bytes(),
                pos: 0,
            }
        }

        pub(super) fn error(&self, msg: &str) -> Error {
            let line = self.s[..self.pos.min(self.s.len())]
                .iter()
                .filter(|&&b| b == b'\n')
                .count()
                + 1;
            Error::Parse {
                what: "language.dat.lua",
                line,
                msg: msg.to_owned(),
            }
        }

        fn peek(&self) -> Option<u8> {
            self.s.get(self.pos).copied()
        }

        /// Skips white space and comments.
        fn ws(&mut self) {
            loop {
                match self.peek() {
                    Some(b) if b.is_ascii_whitespace() => self.pos += 1,
                    Some(b'-') if self.s.get(self.pos + 1) == Some(&b'-') => {
                        self.pos += 2;
                        if let Some(level) = self.long_bracket_level() {
                            self.long_string_body(level);
                        } else {
                            while let Some(b) = self.peek() {
                                self.pos += 1;
                                if b == b'\n' {
                                    break;
                                }
                            }
                        }
                    }
                    _ => return,
                }
            }
        }

        /// If at `[` `=`* `[`, consumes it and returns the level.
        fn long_bracket_level(&mut self) -> Option<usize> {
            if self.peek() != Some(b'[') {
                return None;
            }
            let mut j = self.pos + 1;
            while self.s.get(j) == Some(&b'=') {
                j += 1;
            }
            if self.s.get(j) == Some(&b'[') {
                let level = j - self.pos - 1;
                self.pos = j + 1;
                Some(level)
            } else {
                None
            }
        }

        /// Consumes a long string body up to `]` `=`*level `]`.
        fn long_string_body(&mut self, level: usize) -> String {
            let start = self.pos;
            while self.pos < self.s.len() {
                if self.s[self.pos] == b']' {
                    let mut j = self.pos + 1;
                    while self.s.get(j) == Some(&b'=') {
                        j += 1;
                    }
                    if j - self.pos - 1 == level && self.s.get(j) == Some(&b']') {
                        let body = String::from_utf8_lossy(&self.s[start..self.pos]).into_owned();
                        self.pos = j + 1;
                        return body;
                    }
                }
                self.pos += 1;
            }
            String::from_utf8_lossy(&self.s[start..]).into_owned()
        }

        fn eat(&mut self, b: u8) -> bool {
            self.ws();
            if self.peek() == Some(b) {
                self.pos += 1;
                true
            } else {
                false
            }
        }

        fn name(&mut self) -> Option<String> {
            self.ws();
            let start = self.pos;
            while let Some(b) = self.peek() {
                if b.is_ascii_alphanumeric() || b == b'_' {
                    self.pos += 1;
                } else {
                    break;
                }
            }
            if self.pos > start && !self.s[start].is_ascii_digit() {
                Some(String::from_utf8_lossy(&self.s[start..self.pos]).into_owned())
            } else {
                self.pos = start;
                None
            }
        }

        pub(super) fn chunk(&mut self) -> Result<Value, Error> {
            match self.name().as_deref() {
                Some("return") => {}
                _ => return Err(self.error("expected `return`")),
            }
            let v = self.value(0)?;
            self.ws();
            self.eat(b';');
            self.ws();
            if self.pos < self.s.len() {
                return Err(self.error("unexpected text after the table"));
            }
            Ok(v)
        }

        fn value(&mut self, depth: usize) -> Result<Value, Error> {
            if depth > 64 {
                return Err(self.error("tables nested too deeply"));
            }
            self.ws();
            match self.peek() {
                Some(b'{') => {
                    self.pos += 1;
                    self.table(depth)
                }
                Some(q @ (b'"' | b'\'')) => {
                    self.pos += 1;
                    self.short_string(q).map(Value::Str)
                }
                Some(b'[') => match self.long_bracket_level() {
                    Some(level) => Ok(Value::Str(self.long_string_body(level))),
                    None => Err(self.error("unexpected `[`")),
                },
                Some(b) if b.is_ascii_digit() || b == b'-' || b == b'.' => self.number(),
                _ => match self.name().as_deref() {
                    Some("true") => Ok(Value::Bool(true)),
                    Some("false") => Ok(Value::Bool(false)),
                    Some("nil") => Ok(Value::Nil),
                    _ => Err(self.error("expected a value")),
                },
            }
        }

        fn number(&mut self) -> Result<Value, Error> {
            let start = self.pos;
            if self.peek() == Some(b'-') {
                self.pos += 1;
            }
            while let Some(b) = self.peek() {
                if b.is_ascii_alphanumeric() || b == b'.' {
                    self.pos += 1;
                } else {
                    break;
                }
            }
            let t = String::from_utf8_lossy(&self.s[start..self.pos]).into_owned();
            let parsed = if let Some(hex) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
                i64::from_str_radix(hex, 16).ok().map(|n| n as f64)
            } else {
                t.parse::<f64>().ok()
            };
            parsed
                .map(Value::Num)
                .ok_or_else(|| self.error("bad number"))
        }

        fn short_string(&mut self, quote: u8) -> Result<String, Error> {
            let mut out: Vec<u8> = Vec::new();
            loop {
                let Some(b) = self.peek() else {
                    return Err(self.error("unterminated string"));
                };
                self.pos += 1;
                match b {
                    b'\n' => return Err(self.error("unterminated string")),
                    b'\\' => {
                        let Some(e) = self.peek() else {
                            return Err(self.error("unterminated string"));
                        };
                        self.pos += 1;
                        match e {
                            b'n' => out.push(b'\n'),
                            b't' => out.push(b'\t'),
                            b'r' => out.push(b'\r'),
                            b'a' => out.push(7),
                            b'b' => out.push(8),
                            b'f' => out.push(12),
                            b'v' => out.push(11),
                            b'\n' => out.push(b'\n'),
                            b'0'..=b'9' => {
                                let mut n = u32::from(e - b'0');
                                for _ in 0..2 {
                                    match self.peek() {
                                        Some(d @ b'0'..=b'9') => {
                                            n = n * 10 + u32::from(d - b'0');
                                            self.pos += 1;
                                        }
                                        _ => break,
                                    }
                                }
                                out.push(n.min(255) as u8);
                            }
                            other => out.push(other),
                        }
                    }
                    _ if b == quote => break,
                    _ => out.push(b),
                }
            }
            Ok(String::from_utf8_lossy(&out).into_owned())
        }

        fn table(&mut self, depth: usize) -> Result<Value, Error> {
            let mut fields = Vec::new();
            loop {
                self.ws();
                if self.eat(b'}') {
                    return Ok(Value::Table(fields));
                }
                // [expr] = value
                let save = self.pos;
                if self.peek() == Some(b'[') && self.long_bracket_level().is_none() {
                    self.pos = save + 1;
                    let k = self.value(depth + 1)?;
                    if !self.eat(b']') || !self.eat(b'=') {
                        return Err(self.error("expected `] =`"));
                    }
                    let v = self.value(depth + 1)?;
                    fields.push((Some(k), v));
                } else {
                    self.pos = save;
                    // name = value, or a positional value
                    let before = self.pos;
                    let key = self.name();
                    let is_assign = key.is_some() && {
                        self.ws();
                        self.peek() == Some(b'=') && self.s.get(self.pos + 1) != Some(&b'=')
                    };
                    if is_assign {
                        self.pos += 1;
                        let v = self.value(depth + 1)?;
                        fields.push((key.map(Value::Str), v));
                    } else {
                        self.pos = before;
                        let v = self.value(depth + 1)?;
                        fields.push((None, v));
                    }
                }
                self.ws();
                if !(self.eat(b',') || self.eat(b';')) {
                    self.ws();
                    if self.eat(b'}') {
                        return Ok(Value::Table(fields));
                    }
                    return Err(self.error("expected `,` or `}`"));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn language_dat() {
        let text = "% comment\nenglish hyphen.tex % do not change!\n=usenglish\n=american\n\n\
                    dumylang\tdumyhyph.tex    % for testing\ngerman loadhyph-de.tex hyphenex.tex\n";
        let v = parse_language_dat(text).unwrap();
        assert_eq!(v.len(), 3);
        assert_eq!(v[0].name, "english");
        assert_eq!(v[0].file, "hyphen.tex");
        assert_eq!(v[0].synonyms, vec!["usenglish", "american"]);
        assert_eq!(v[2].exceptions_file.as_deref(), Some("hyphenex.tex"));
        assert!(parse_language_dat("=orphan\n").is_err());
    }

    #[test]
    fn language_dat_lua() {
        let text = r#"-- header
--[[ block
comment ]]
return {
	["english"]={
		loader="hyphen.tex",
		special="language0", -- should be dumped in the format
		lefthyphenmin=2,
		righthyphenmin=3,
		synonyms={"usenglish","USenglish","american"},
	},
	['german-x-latest'] = {
		loader = 'loadhyph-de-x-latest.tex',
		lefthyphenmin = 2, righthyphenmin = 2,
		synonyms = { },
		patterns = "hyph-de-1996.pat.txt,extra.pat.txt",
		hyphenation = '',
	};
-- END of language.us.lua (missing '}' appended after all entries)
}
"#;
        let v = parse_language_dat_lua(text).unwrap();
        assert_eq!(v.len(), 2);
        assert_eq!(v[0].name, "english");
        assert_eq!(v[0].special.as_deref(), Some("language0"));
        assert_eq!(v[0].synonyms, vec!["usenglish", "USenglish", "american"]);
        assert_eq!(v[0].left_hyphen_min, Some(2));
        assert_eq!(v[1].patterns, vec!["hyph-de-1996.pat.txt", "extra.pat.txt"]);
        assert!(v[1].hyphenation.is_empty());
        assert_eq!(v[1].right_hyphen_min, Some(2));
        for bad in [
            "",
            "return",
            "return {",
            "return {a=}",
            "return {\"x}",
            "x = 1",
        ] {
            assert!(parse_language_dat_lua(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn tex_extraction() {
        let text = "% The Plain TeX hyphenation tables\n\\patterns{ % just type <return>\n.ach4\n.ad4der\n}\n\
                    \\hyphenation{ % Do NOT make any alterations\nas-so-ciate\nta-ble\n}\n";
        let t = extract_tex_hyphenation(text);
        assert_eq!(t.patterns.len(), 1);
        assert_eq!(
            t.patterns[0].split_whitespace().collect::<Vec<_>>(),
            vec![".ach4", ".ad4der"]
        );
        assert_eq!(
            t.exceptions[0].split_whitespace().collect::<Vec<_>>(),
            vec!["as-so-ciate", "ta-ble"]
        );
        let t =
            extract_tex_hyphenation("\\begingroup\\patterns{ % dummy\n.ach4\nz4zy\n}\\endgroup");
        assert_eq!(t.patterns[0].split_whitespace().count(), 2);
    }
}
