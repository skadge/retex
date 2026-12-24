//! PDF objects as read from a file, and their lexical syntax
//! (ISO 32000-1:2008, §7.2–7.3).
//!
//! Names and strings keep their source spelling (`/A#20B`, `(a\(b)`,
//! `<48 65>`): LuaTeX copies them verbatim into the output, so they are
//! never decoded. Numbers are parsed, because LuaTeX rewrites them.

use std::rc::Rc;

/// A PDF object.
#[derive(Clone, Debug, PartialEq)]
pub enum Object {
    /// `null`.
    Null,
    /// `true` or `false`.
    Bool(bool),
    /// An integer (LuaTeX keeps 32 bits; see [`Object::Int`]'s users).
    Int(i64),
    /// A real number.
    Real(f64),
    /// A name: the bytes after `/`, as written (`#xx` escapes kept).
    Name(Vec<u8>),
    /// A string as written, delimiters included: `(…)` or `<…>`.
    String(Vec<u8>),
    /// An array.
    Array(Vec<Object>),
    /// A dictionary.
    Dict(Dict),
    /// An indirect reference: object number and generation.
    Ref(u32, u16),
    /// A stream (only as an indirect object).
    Stream(Rc<Stream>),
}

impl Object {
    /// The integer value, also for reals with an integral value.
    pub fn as_i64(&self) -> Option<i64> {
        match *self {
            Object::Int(i) => Some(i),
            Object::Real(r) if r.fract() == 0.0 && r.abs() < 1e15 => Some(r as i64),
            _ => None,
        }
    }

    /// The numeric value of an integer or real.
    pub fn as_f64(&self) -> Option<f64> {
        match *self {
            Object::Int(i) => Some(i as f64),
            Object::Real(r) => Some(r),
            _ => None,
        }
    }

    /// The name, if this is one.
    pub fn as_name(&self) -> Option<&[u8]> {
        match self {
            Object::Name(n) => Some(n),
            _ => None,
        }
    }

    /// The dictionary, if this is one (a stream's dictionary too).
    pub fn as_dict(&self) -> Option<&Dict> {
        match self {
            Object::Dict(d) => Some(d),
            Object::Stream(s) => Some(&s.dict),
            _ => None,
        }
    }
}

/// A dictionary: entries in file order (keys without the `/`, as written).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Dict(pub Vec<(Vec<u8>, Object)>);

impl Dict {
    /// The value of `key` (the first one, if repeated).
    pub fn get(&self, key: &[u8]) -> Option<&Object> {
        self.0.iter().find(|(k, _)| k == key).map(|(_, v)| v)
    }
}

/// A stream: its dictionary and where its data lies in the file.
#[derive(Clone, Debug, PartialEq)]
pub struct Stream {
    /// The stream dictionary as written (including `/Length`).
    pub dict: Dict,
    /// Offset of the data in the file.
    pub start: usize,
    /// Length of the data.
    pub len: usize,
}

/// Lexical errors.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SyntaxError(pub usize);

/// Whitespace (§7.2.2).
pub fn is_white(b: u8) -> bool {
    matches!(b, 0 | 9 | 10 | 12 | 13 | 32)
}

/// Delimiters (§7.2.2).
pub fn is_delim(b: u8) -> bool {
    matches!(
        b,
        b'(' | b')' | b'<' | b'>' | b'[' | b']' | b'{' | b'}' | b'/' | b'%'
    )
}

/// Maximum nesting of arrays and dictionaries.
const MAX_DEPTH: usize = 256;

/// A cursor over PDF syntax.
pub struct Lexer<'a> {
    /// The bytes.
    pub data: &'a [u8],
    /// The current position.
    pub pos: usize,
}

impl<'a> Lexer<'a> {
    /// A lexer at `pos`.
    pub fn new(data: &'a [u8], pos: usize) -> Self {
        Lexer {
            data,
            pos: pos.min(data.len()),
        }
    }

    fn peek(&self) -> Option<u8> {
        self.data.get(self.pos).copied()
    }

    /// Skips whitespace and comments.
    pub fn skip_ws(&mut self) {
        while let Some(b) = self.peek() {
            if is_white(b) {
                self.pos += 1;
            } else if b == b'%' {
                while let Some(b) = self.peek() {
                    if b == b'\n' || b == b'\r' {
                        break;
                    }
                    self.pos += 1;
                }
            } else {
                break;
            }
        }
    }

    /// Reads a regular-character token (keyword or number) without moving
    /// past it if `consume` is false.
    pub fn token(&mut self) -> &'a [u8] {
        self.skip_ws();
        let start = self.pos;
        while let Some(b) = self.peek() {
            if is_white(b) || is_delim(b) {
                break;
            }
            self.pos += 1;
        }
        &self.data[start..self.pos]
    }

    /// Reads the keyword `kw` if it comes next.
    pub fn keyword(&mut self, kw: &[u8]) -> bool {
        let save = self.pos;
        if self.token() == kw {
            true
        } else {
            self.pos = save;
            false
        }
    }

    /// Reads an unsigned integer token.
    pub fn uint(&mut self) -> Option<u64> {
        let save = self.pos;
        let t = self.token();
        if !t.is_empty() && t.len() <= 18 && t.iter().all(u8::is_ascii_digit) {
            Some(t.iter().fold(0, |a, &d| a * 10 + u64::from(d - b'0')))
        } else {
            self.pos = save;
            None
        }
    }

    fn err<T>(&self) -> Result<T, SyntaxError> {
        Err(SyntaxError(self.pos))
    }

    /// Parses one object. Streams are not recognized here (the caller
    /// checks for `stream` after a dictionary).
    pub fn object(&mut self) -> Result<Object, SyntaxError> {
        self.object_at(0)
    }

    fn object_at(&mut self, depth: usize) -> Result<Object, SyntaxError> {
        if depth > MAX_DEPTH {
            return self.err();
        }
        self.skip_ws();
        let Some(b) = self.peek() else {
            return self.err();
        };
        match b {
            b'/' => {
                self.pos += 1;
                let start = self.pos;
                while let Some(b) = self.peek() {
                    if is_white(b) || is_delim(b) {
                        break;
                    }
                    self.pos += 1;
                }
                Ok(Object::Name(self.data[start..self.pos].to_vec()))
            }
            b'(' => {
                let start = self.pos;
                self.pos += 1;
                let mut nest = 1;
                while nest > 0 {
                    let Some(b) = self.peek() else {
                        return self.err();
                    };
                    self.pos += 1;
                    match b {
                        b'\\' => self.pos += 1,
                        b'(' => nest += 1,
                        b')' => nest -= 1,
                        _ => {}
                    }
                }
                self.pos = self.pos.min(self.data.len());
                Ok(Object::String(self.data[start..self.pos].to_vec()))
            }
            b'<' if self.data.get(self.pos + 1) == Some(&b'<') => {
                self.pos += 2;
                let mut entries = Vec::new();
                loop {
                    self.skip_ws();
                    match self.peek() {
                        Some(b'>') => {
                            if self.data.get(self.pos + 1) != Some(&b'>') {
                                return self.err();
                            }
                            self.pos += 2;
                            return Ok(Object::Dict(Dict(entries)));
                        }
                        Some(b'/') => {
                            let Object::Name(k) = self.object_at(depth + 1)? else {
                                unreachable!("a slash starts a name")
                            };
                            let v = self.object_at(depth + 1)?;
                            entries.push((k, v));
                        }
                        _ => return self.err(),
                    }
                }
            }
            b'<' => {
                let start = self.pos;
                let Some(len) = self.data[start..].iter().position(|&c| c == b'>') else {
                    return self.err();
                };
                self.pos = start + len + 1;
                Ok(Object::String(self.data[start..self.pos].to_vec()))
            }
            b'[' => {
                self.pos += 1;
                let mut items = Vec::new();
                loop {
                    self.skip_ws();
                    if self.peek() == Some(b']') {
                        self.pos += 1;
                        return Ok(Object::Array(items));
                    }
                    items.push(self.object_at(depth + 1)?);
                }
            }
            _ => {
                let start = self.pos;
                let t = self.token();
                match t {
                    b"true" => Ok(Object::Bool(true)),
                    b"false" => Ok(Object::Bool(false)),
                    b"null" => Ok(Object::Null),
                    _ => match number(t) {
                        Some(Object::Int(n)) if n >= 0 && !t.starts_with(b"+") => {
                            // `n g R`?
                            let save = self.pos;
                            if let Some(g) = self.uint()
                                && self.keyword(b"R")
                                && n <= i64::from(u32::MAX)
                            {
                                return Ok(Object::Ref(n as u32, g.min(65535) as u16));
                            }
                            self.pos = save;
                            Ok(Object::Int(n))
                        }
                        Some(o) => Ok(o),
                        None => {
                            self.pos = start;
                            self.err()
                        }
                    },
                }
            }
        }
    }
}

/// Parses a number token: integers wrap like LuaTeX's 32-bit integers when
/// written, reals are `[+-]digits.digits`.
pub fn number(t: &[u8]) -> Option<Object> {
    let (neg, digits) = match t.first() {
        Some(b'-') => (true, &t[1..]),
        Some(b'+') => (false, &t[1..]),
        _ => (false, t),
    };
    if digits.is_empty() {
        return None;
    }
    let dots = digits.iter().filter(|&&c| c == b'.').count();
    if dots > 1 || !digits.iter().all(|&c| c.is_ascii_digit() || c == b'.') || digits == b"." {
        return None;
    }
    if dots == 0 {
        let v = digits.iter().fold(0i64, |a, &d| {
            a.wrapping_mul(10).wrapping_add(i64::from(d - b'0'))
        });
        return Some(Object::Int(if neg { v.wrapping_neg() } else { v }));
    }
    let s = std::str::from_utf8(digits).ok()?;
    // Rust's float syntax accepts `3.` and `.5`.
    let v: f64 = s.parse().ok()?;
    Some(Object::Real(if neg { -v } else { v }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(s: &str) -> Object {
        Lexer::new(s.as_bytes(), 0).object().unwrap()
    }

    #[test]
    fn objects() {
        assert_eq!(parse("12 0 R"), Object::Ref(12, 0));
        assert_eq!(parse("12 0"), Object::Int(12));
        assert_eq!(parse("-.5"), Object::Real(-0.5));
        assert_eq!(parse("3."), Object::Real(3.0));
        assert_eq!(parse("+5"), Object::Int(5));
        assert_eq!(parse("/A#20B"), Object::Name(b"A#20B".to_vec()));
        assert_eq!(parse("(a\\)(b))"), Object::String(b"(a\\)(b))".to_vec()));
        assert_eq!(parse("<48 65>"), Object::String(b"<48 65>".to_vec()));
        assert_eq!(
            parse("<</K[1 2 0 R/N]%c\n/D<<>>>>"),
            Object::Dict(Dict(vec![
                (
                    b"K".to_vec(),
                    Object::Array(vec![
                        Object::Int(1),
                        Object::Ref(2, 0),
                        Object::Name(b"N".to_vec())
                    ])
                ),
                (b"D".to_vec(), Object::Dict(Dict::default())),
            ]))
        );
    }

    #[test]
    fn malformed() {
        for s in ["<< /A", "[1 2", "(abc", "1.5e3", "<< 1 2 >>", "<<", "--1"] {
            assert!(Lexer::new(s.as_bytes(), 0).object().is_err(), "{s}");
        }
        let deep = "[".repeat(10000);
        assert!(Lexer::new(deep.as_bytes(), 0).object().is_err());
    }
}
