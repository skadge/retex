//! BibTeX-format data sources, as biber reads them (through the btparse
//! library): `@string` macros, `#` concatenation, `@comment` skipping its
//! braced text, white space collapsed in values, a syntax error skipping
//! to the next `@`.

use std::collections::HashMap;

/// An entry as read: its type (lower case), key, fields (names lower
/// case) in order, and line.
#[derive(Debug, Clone)]
pub(crate) struct RawEntry {
    pub ty: String,
    pub key: String,
    pub fields: Vec<(String, String)>,
    pub line: u32,
}

/// A message of the reader: warning (false) or error (true), and text
/// (without the `BibTeX subsystem:` prefix, which the caller adds).
#[derive(Debug, Clone)]
pub(crate) struct Message {
    pub error: bool,
    pub line: u32,
    pub text: String,
}

/// What a data source holds.
#[derive(Debug, Default)]
pub(crate) struct BibData {
    pub entries: Vec<RawEntry>,
    pub preambles: Vec<String>,
    pub messages: Vec<Message>,
    /// Keys of entries that did not parse.
    pub bad_entries: Vec<String>,
}

struct Parser<'a> {
    s: &'a [char],
    pos: usize,
    line: u32,
    macros: &'a mut HashMap<String, String>,
    out: BibData,
}

/// How parsing an item stopped: skip to the next `@`, or stop reading
/// the source (btparse gives up after most syntax errors).
enum Skip {
    Next,
    Stop,
}

/// The month macros biber predefines.
pub(crate) fn month_macros() -> HashMap<String, String> {
    [
        "jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec",
    ]
    .iter()
    .enumerate()
    .map(|(i, m)| (m.to_string(), (i + 1).to_string()))
    .collect()
}

/// Reads a data source. `macros` holds the `@string` definitions, which
/// carry over between the sources of a section.
pub(crate) fn parse(text: &str, macros: &mut HashMap<String, String>) -> BibData {
    let chars: Vec<char> = text.chars().collect();
    let mut p = Parser {
        s: &chars,
        pos: 0,
        line: 1,
        macros,
        out: BibData::default(),
    };
    p.run();
    p.out
}

fn is_id_char(c: char) -> bool {
    !(c.is_whitespace() || "\"#%'(),={}".contains(c))
}

/// What btparse expects where a value is missing.
const EXPECTED_VALUE: &str = "expected one of: number, name (entry type, key, field, or macro name) or quoted string ({...} or \"...\")";

impl Parser<'_> {
    fn peek(&self) -> Option<char> {
        self.s.get(self.pos).copied()
    }

    fn bump(&mut self) -> Option<char> {
        let c = self.peek()?;
        self.pos += 1;
        if c == '\n' {
            self.line += 1;
        }
        Some(c)
    }

    /// White space, and `%` comments to the end of their line.
    fn skip_white(&mut self) {
        loop {
            match self.peek() {
                Some(c) if c.is_whitespace() => {
                    self.bump();
                }
                Some('%') => {
                    while self.peek().is_some_and(|c| c != '\n') {
                        self.bump();
                    }
                }
                _ => return,
            }
        }
    }

    fn run(&mut self) {
        loop {
            // Up to the next `@`, counting junk (but comments).
            let mut junk = 0;
            loop {
                match self.peek() {
                    None | Some('@') => break,
                    Some('%') => self.skip_white(),
                    Some(c) => {
                        if !c.is_whitespace() {
                            junk += 1;
                        }
                        self.bump();
                    }
                }
            }
            if junk > 0 {
                self.warn(format!(
                    "warning: {junk} characters of junk seen at toplevel"
                ));
            }
            if self.bump().is_none() {
                return;
            }
            if let Err(Skip::Stop) = self.item() {
                return;
            }
        }
    }

    fn warn(&mut self, text: String) {
        self.out.messages.push(Message {
            error: false,
            line: self.line,
            text,
        });
    }

    fn error(&mut self, text: String, skip: Skip) -> Skip {
        self.out.messages.push(Message {
            error: true,
            line: self.line,
            text,
        });
        skip
    }

    /// The token at the position, as btparse names it in errors.
    fn found(&self) -> String {
        let rest = &self.s[self.pos..];
        let Some(&c) = rest.first() else {
            return "end of file".to_owned();
        };
        let tok: String = match c {
            '@' => rest
                .iter()
                .take_while(|c| **c == '@' || is_id_char(**c))
                .collect(),
            '{' | '"' => {
                // A string, delimiters included.
                let mut level = 0;
                let mut out = String::new();
                for (k, &ch) in rest.iter().enumerate() {
                    out.push(ch);
                    match ch {
                        '{' => level += 1,
                        '}' => level -= 1,
                        '"' if c == '"' && k > 0 && level == 0 => break,
                        _ => {}
                    }
                    if c == '{' && level == 0 {
                        break;
                    }
                }
                out
            }
            c if is_id_char(c) => rest.iter().take_while(|c| is_id_char(**c)).collect(),
            c => c.to_string(),
        };
        format!("\"{tok}\"")
    }

    fn ident(&mut self) -> String {
        let start = self.pos;
        while self.peek().is_some_and(is_id_char) {
            self.bump();
        }
        self.s[start..self.pos].iter().collect()
    }

    fn item(&mut self) -> Result<(), Skip> {
        self.skip_white();
        let ty = self.ident().to_lowercase();
        if ty.is_empty() {
            let f = format!("\"{}\"", self.peek().map(String::from).unwrap_or_default());
            let tok = f.clone();
            let e = self.error(
                format!(
                    "syntax error: found {f}, expected name (entry type, key, field, or macro name)"
                ),
                Skip::Stop,
            );
            self.warn(format!(
                "warning: {tok} in strange place -- should get a syntax error"
            ));
            return Err(e);
        }
        self.skip_white();
        let close = match self.peek() {
            Some('{') => '}',
            Some('(') => ')',
            _ => {
                let f = self.found();
                return Err(self.error(
                    format!("syntax error: found {f}, expected \"{{\" or \"(\""),
                    Skip::Stop,
                ));
            }
        };
        self.bump();
        match ty.as_str() {
            "comment" => {
                // Balanced text, ignored.
                let open = if close == '}' { '{' } else { '(' };
                let mut level = 1;
                while let Some(c) = self.bump() {
                    if c == open {
                        level += 1;
                    } else if c == close {
                        level -= 1;
                        if level == 0 {
                            break;
                        }
                    }
                }
                Ok(())
            }
            "preamble" => {
                self.skip_white();
                let v = self.value(close, false)?;
                self.skip_white();
                self.end_of_entry(close)?;
                self.out.preambles.push(v);
                Ok(())
            }
            "string" => {
                self.skip_white();
                let name = self.ident().to_lowercase();
                self.skip_white();
                if self.peek() != Some('=') {
                    let f = self.found();
                    return Err(self.error(
                        format!("syntax error: found {f}, expected \"=\""),
                        Skip::Stop,
                    ));
                }
                self.bump();
                self.skip_white();
                // btparse reports undefined macros of `@string` twice.
                let v = self.value(close, true)?;
                self.skip_white();
                self.end_of_entry(close)?;
                self.macros.insert(name, v);
                Ok(())
            }
            _ => self.entry(ty, close),
        }
    }

    fn end_of_entry(&mut self, close: char) -> Result<(), Skip> {
        if self.peek() == Some(close) {
            self.bump();
            return Ok(());
        }
        let f = self.found();
        Err(self.error(
            format!(
                "syntax error: found {f}, expected end of entry (\"}}\" or \")\") (skipping to next \"@\")"
            ),
            Skip::Next,
        ))
    }

    fn entry(&mut self, ty: String, close: char) -> Result<(), Skip> {
        self.skip_white();
        let start = self.pos;
        while let Some(c) = self.peek() {
            if c == ','
                || c.is_whitespace()
                || c == close
                || c == '('
                || c == ')'
                || (close == '}' && c == '}')
            {
                break;
            }
            self.bump();
        }
        let key: String = self.s[start..self.pos].iter().collect();
        let line = self.line;
        if self.peek() == Some('(') {
            let f = self.found();
            let e = self.error(
                format!("syntax error: found {f}, expected \",\""),
                Skip::Stop,
            );
            self.warn(format!(
                "warning: {f} in strange place -- should get a syntax error"
            ));
            return Err(e);
        }
        let mut entry = RawEntry {
            ty,
            key,
            fields: Vec::new(),
            line,
        };
        self.skip_white();
        loop {
            match self.peek() {
                Some(c) if c == close => {
                    self.bump();
                    break;
                }
                Some(',') => {
                    self.bump();
                    self.skip_white();
                    if self.peek() == Some(close) {
                        continue;
                    }
                    if self.peek().is_some_and(|c| c.is_ascii_digit()) {
                        let name = self.ident();
                        let e = self.error(
                            format!("syntax error: invalid field name \"{name}\": cannot start with digit"),
                            Skip::Stop,
                        );
                        self.out.bad_entries.push(entry.key.clone());
                        return Err(e);
                    }
                    let name = self.ident().to_lowercase();
                    if name.is_empty() {
                        let f = self.found();
                        return Err(self.error(
                            format!("syntax error: found {f}, expected name (entry type, key, field, or macro name)"),
                            Skip::Stop,
                        ));
                    }
                    self.skip_white();
                    if self.peek() != Some('=') {
                        let f = self.found();
                        return Err(self.error(
                            format!("syntax error: found {f}, expected \"=\""),
                            Skip::Stop,
                        ));
                    }
                    self.bump();
                    self.skip_white();
                    let v = self.value(close, false)?;
                    // A repeated field: the last value counts.
                    entry.fields.retain(|(k, _)| *k != name);
                    entry.fields.push((name, v));
                    self.skip_white();
                }
                _ => {
                    if entry.fields.is_empty() && self.peek().is_some_and(is_id_char) {
                        let f = self.found();
                        return Err(self.error(
                            format!("syntax error: found {f}, expected \",\""),
                            Skip::Stop,
                        ));
                    }
                    let f = self.found();
                    return Err(self.error(
                        format!(
                            "syntax error: found {f}, expected end of entry (\"}}\" or \")\") (skipping to next \"@\")"
                        ),
                        Skip::Next,
                    ));
                }
            }
        }
        self.out.entries.push(entry);
        Ok(())
    }

    /// A value: simple values joined by `#`, white space collapsed.
    fn value(&mut self, close: char, twice: bool) -> Result<String, Skip> {
        let mut out = String::new();
        loop {
            match self.peek() {
                Some('{') => {
                    self.bump();
                    out.push_str(&self.delimited('}')?);
                }
                Some('"') => {
                    self.bump();
                    out.push_str(&self.delimited('"')?);
                }
                Some(c) if is_id_char(c) => {
                    let line = self.line;
                    let name = self.ident();
                    // A number; anything else, `5230.24` or `257--268`
                    // too, is a macro name (observed with biber).
                    if name.bytes().all(|b| b.is_ascii_digit()) {
                        out.push_str(&name);
                    } else if let Some(v) = self.macros.get(&name.to_lowercase()) {
                        out.push_str(&v.clone());
                    } else {
                        for _ in 0..if twice { 2 } else { 1 } {
                            self.out.messages.push(Message {
                                error: false,
                                line,
                                text: format!("warning: undefined macro \"{name}\""),
                            });
                        }
                    }
                }
                _ => {
                    let f = self.found();
                    let _ = close;
                    return Err(self.error(
                        format!("syntax error: found {f}, {EXPECTED_VALUE}"),
                        Skip::Stop,
                    ));
                }
            }
            self.skip_white();
            if self.peek() == Some('#') {
                self.bump();
                self.skip_white();
                continue;
            }
            break;
        }
        Ok(collapse(&out))
    }

    /// The text up to the closing delimiter (braces balanced inside).
    fn delimited(&mut self, end: char) -> Result<String, Skip> {
        let mut out = String::new();
        let mut level = 0u32;
        loop {
            let Some(c) = self.bump() else {
                return Err(self.error(
                    format!("syntax error: at end of input, {EXPECTED_VALUE}"),
                    Skip::Stop,
                ));
            };
            match c {
                '{' => level += 1,
                '}' if level > 0 => level -= 1,
                '}' if end == '}' => return Ok(out),
                c if c == end && level == 0 => return Ok(out),
                _ => {}
            }
            out.push(c);
        }
    }
}

/// White space: a line end with the spaces before it and the white space
/// after it, or a run of spaces, is a single space; other tabs and
/// no-break spaces stay. Spaces go at the ends.
fn collapse(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let c: Vec<char> = s.chars().collect();
    let mut i = 0;
    while i < c.len() {
        if matches!(c[i], ' ' | '\t' | '\n' | '\r') {
            let mut j = i;
            while j < c.len() && matches!(c[j], ' ' | '\t' | '\n' | '\r') {
                j += 1;
            }
            let mut run = &c[i..j];
            // A line end takes the spaces before it and the white space
            // after it.
            let nl = run.iter().position(|&x| x == '\n' || x == '\r');
            if let Some(p) = nl {
                run = &run[..p];
                while run.last() == Some(&' ') {
                    run = &run[..run.len() - 1];
                }
            }
            for (k, &x) in run.iter().enumerate() {
                if x != ' ' || k == 0 || run[k - 1] != ' ' {
                    out.push(x);
                }
            }
            if nl.is_some() {
                out.push(' ');
            }
            i = j;
        } else {
            out.push(c[i]);
            i += 1;
        }
    }
    out.trim_matches(' ').to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn macros_and_concatenation() {
        let mut m = month_macros();
        let d = parse(
            "@string{foo = \"Foo\"}\n@book{a, title = \"a \" # foo # {  b   c } # 1984, month = jan}",
            &mut m,
        );
        let e = &d.entries[0];
        assert_eq!(e.key, "a");
        assert_eq!(e.fields[0], ("title".into(), "a Foo b c 1984".into()));
        assert_eq!(e.fields[1], ("month".into(), "1".into()));
    }

    /// Unbraced values that are not numbers are macro names, undefined
    /// ones a warning (biber: `undefined macro "5230.24"`).
    #[test]
    fn unbraced_values_not_numbers_are_macro_names() {
        let mut m = month_macros();
        let d = parse(
            "@manual{a, number = 5230.24, pages = 257--268, year = 2018, volume = 7 # foo}",
            &mut m,
        );
        let e = &d.entries[0];
        assert_eq!(e.key, "a");
        assert!(
            e.fields.contains(&("year".into(), "2018".into())),
            "{:?}",
            e.fields
        );
        let warnings: Vec<_> = d.messages.iter().map(|m| m.text.as_str()).collect();
        assert_eq!(
            warnings,
            [
                "warning: undefined macro \"5230.24\"",
                "warning: undefined macro \"257--268\"",
                "warning: undefined macro \"foo\"",
            ]
        );
        assert!(d.messages.iter().all(|m| !m.error));
    }
}
