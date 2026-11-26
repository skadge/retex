//! The part of TOML that a bundle's `MANIFEST.toml` and its lock file
//! use: `key = value` lines with strings, integers and arrays of
//! strings, at the top and in `[[NAME]]` tables, and `#` comments.
//! retex writes both files; anything else is an error.

/// A value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Value {
    /// `"text"`.
    Str(String),
    /// `42`.
    Int(i64),
    /// `["a", "b"]`.
    List(Vec<String>),
}

/// The `key = value` pairs of a table, in their order.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Table(pub Vec<(String, Value)>);

impl Table {
    /// The value of `key`.
    pub fn get(&self, key: &str) -> Option<&Value> {
        self.0.iter().find(|(k, _)| k == key).map(|(_, v)| v)
    }

    /// The string `key`.
    pub fn str(&self, key: &str) -> Option<&str> {
        match self.get(key)? {
            Value::Str(s) => Some(s),
            _ => None,
        }
    }

    /// The integer `key`.
    pub fn int(&self, key: &str) -> Option<i64> {
        match self.get(key)? {
            Value::Int(n) => Some(*n),
            _ => None,
        }
    }

    /// The array of strings `key` (empty when missing).
    pub fn list(&self, key: &str) -> Vec<String> {
        match self.get(key) {
            Some(Value::List(l)) => l.clone(),
            _ => Vec::new(),
        }
    }
}

/// A file: its top-level table and its `[[NAME]]` tables, in order.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Doc {
    /// The pairs before the first `[[NAME]]`.
    pub top: Table,
    /// Each `[[NAME]]` table with its name.
    pub tables: Vec<(String, Table)>,
}

impl Doc {
    /// The tables named `name`.
    pub fn tables<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a Table> + 'a {
        self.tables
            .iter()
            .filter(move |(n, _)| n == name)
            .map(|(_, t)| t)
    }
}

/// Reads `text`. The error names the line.
pub fn parse(text: &str) -> Result<Doc, String> {
    let mut doc = Doc::default();
    for (n, raw) in text.lines().enumerate() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let bad = |what: &str| format!("line {}: {what}: {raw}", n + 1);
        if let Some(name) = line.strip_prefix("[[").and_then(|l| l.strip_suffix("]]")) {
            doc.tables.push((name.trim().to_owned(), Table::default()));
            continue;
        }
        let (key, value) = line
            .split_once('=')
            .ok_or_else(|| bad("not `key = value`"))?;
        let key = key.trim();
        if key.is_empty()
            || !key
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        {
            return Err(bad("not a key"));
        }
        let (value, rest) = parse_value(value.trim()).ok_or_else(|| bad("not a value"))?;
        let rest = rest.trim();
        if !rest.is_empty() && !rest.starts_with('#') {
            return Err(bad("text after the value"));
        }
        let table = match doc.tables.last_mut() {
            Some((_, t)) => t,
            None => &mut doc.top,
        };
        table.0.push((key.to_owned(), value));
    }
    Ok(doc)
}

/// A value at the start of `s`, and what follows it.
fn parse_value(s: &str) -> Option<(Value, &str)> {
    if s.starts_with('"') {
        let (text, rest) = parse_string(s)?;
        return Some((Value::Str(text), rest));
    }
    if let Some(mut rest) = s.strip_prefix('[') {
        let mut items = Vec::new();
        loop {
            rest = rest.trim_start();
            if let Some(r) = rest.strip_prefix(']') {
                return Some((Value::List(items), r));
            }
            let (item, r) = parse_string(rest)?;
            items.push(item);
            rest = r.trim_start();
            rest = rest.strip_prefix(',').unwrap_or(rest);
        }
    }
    let end = s
        .find(|c: char| !(c.is_ascii_digit() || c == '-'))
        .unwrap_or(s.len());
    let n = s[..end].parse().ok()?;
    Some((Value::Int(n), &s[end..]))
}

/// A string in double quotes at the start of `s` (with the escapes `\"`
/// and `\\`), and what follows it.
fn parse_string(s: &str) -> Option<(String, &str)> {
    let mut chars = s.strip_prefix('"')?.char_indices();
    let mut out = String::new();
    while let Some((i, c)) = chars.next() {
        match c {
            '"' => return Some((out, &s[i + 2..])),
            '\\' => out.push(chars.next()?.1),
            c => out.push(c),
        }
    }
    None
}

/// Writes files that [`parse`] reads.
#[derive(Debug, Default)]
pub struct Writer(String);

/// `s` in double quotes.
fn quoted(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
}

impl Writer {
    /// A comment line (`# text`).
    pub fn comment(&mut self, text: &str) -> &mut Self {
        for l in text.lines() {
            self.0.push_str(&format!("# {l}\n").replace("# \n", "#\n"));
        }
        self
    }

    /// `key = "value"`.
    pub fn str(&mut self, key: &str, value: &str) -> &mut Self {
        self.0.push_str(&format!("{key} = {}\n", quoted(value)));
        self
    }

    /// `key = value`.
    pub fn int(&mut self, key: &str, value: i64) -> &mut Self {
        self.0.push_str(&format!("{key} = {value}\n"));
        self
    }

    /// `key = ["a", "b"]`.
    pub fn list(&mut self, key: &str, values: &[String]) -> &mut Self {
        let items: Vec<String> = values.iter().map(|v| quoted(v)).collect();
        self.0
            .push_str(&format!("{key} = [{}]\n", items.join(", ")));
        self
    }

    /// A blank line and `[[name]]`.
    pub fn table(&mut self, name: &str) -> &mut Self {
        self.0.push_str(&format!("\n[[{name}]]\n"));
        self
    }

    /// The text.
    pub fn finish(&mut self) -> String {
        std::mem::take(&mut self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip() {
        let text = Writer::default()
            .comment("A lock.\n\nSecond line.")
            .int("format", 1)
            .str("name", "co\"re\\")
            .list("exclude", &["fonts/afm/".into(), "*.pfm".into()])
            .table("package")
            .str("name", "latex")
            .int("revision", 80868)
            .table("package")
            .str("name", "lm")
            .list("licence", &[])
            .finish();
        assert!(text.starts_with("# A lock.\n#\n# Second line.\nformat = 1\n"));
        let doc = parse(&text).unwrap();
        assert_eq!(doc.top.int("format"), Some(1));
        assert_eq!(doc.top.str("name"), Some("co\"re\\"));
        assert_eq!(doc.top.list("exclude"), ["fonts/afm/", "*.pfm"]);
        let p: Vec<_> = doc.tables("package").collect();
        assert_eq!(p.len(), 2);
        assert_eq!(p[0].int("revision"), Some(80868));
        assert_eq!(p[1].get("licence"), Some(&Value::List(vec![])));
        assert!(parse("name = \"x\" y").is_err());
        assert!(parse("just text").is_err());
        assert!(parse("n = [\"a\"").is_err());
    }
}
