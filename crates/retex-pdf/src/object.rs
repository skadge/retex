//! PDF objects and their serialization in LuaTeX's layout.
//!
//! LuaTeX writes objects with single spaces between tokens and spaces inside
//! the delimiters: `<< /Type /Page /Parent 5 0 R >>`, `[ 0 0 595.276 841.89 ]`.
//! Empty dictionaries and arrays are `<< >>` and `[ ]`. [`Obj`] serializes in
//! exactly that style, so objects built with it can be diffed against
//! LuaTeX's uncompressed output.

use crate::num::write_fixed;

/// An indirect object reference `n 0 R`. Generation numbers are always 0.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ObjRef(pub u32);

impl ObjRef {
    /// The object number.
    pub fn num(self) -> u32 {
        self.0
    }
}

impl std::fmt::Display for ObjRef {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} 0 R", self.0)
    }
}

/// A PDF object.
#[derive(Clone, Debug, PartialEq)]
pub enum Obj {
    /// `null`
    Null,
    /// `true` / `false`
    Bool(bool),
    /// An integer.
    Int(i64),
    /// A fixed-point real: `value × 10^-digits`, printed without trailing
    /// zeros.
    Fixed {
        /// The scaled value.
        value: i64,
        /// Number of decimals.
        digits: u32,
    },
    /// A name, given without the leading slash. Characters outside the
    /// regular set are written as `#xx`.
    Name(String),
    /// A literal string `( … )`.
    Str(Vec<u8>),
    /// A hexadecimal string `< … >`, written in upper case.
    Hex(Vec<u8>),
    /// An array.
    Array(Vec<Obj>),
    /// A dictionary; keys are names without the leading slash, written in
    /// the given order.
    Dict(Vec<(String, Obj)>),
    /// An indirect reference.
    Ref(ObjRef),
    /// Pre-serialized PDF text, written verbatim.
    Raw(Vec<u8>),
}

impl Obj {
    /// Shorthand for a name object.
    pub fn name(s: &str) -> Obj {
        Obj::Name(s.to_owned())
    }

    /// Shorthand for a literal string object.
    pub fn str(s: &str) -> Obj {
        Obj::Str(s.as_bytes().to_vec())
    }

    /// Serializes the object, appending to `out`.
    pub fn write(&self, out: &mut Vec<u8>) {
        match self {
            Obj::Null => out.extend_from_slice(b"null"),
            Obj::Bool(b) => out.extend_from_slice(if *b { b"true" } else { b"false" }),
            Obj::Int(i) => out.extend_from_slice(i.to_string().as_bytes()),
            Obj::Fixed { value, digits } => write_fixed(out, *value, *digits),
            Obj::Name(n) => write_name(out, n),
            Obj::Str(s) => write_literal_string(out, s),
            Obj::Hex(h) => write_hex_string(out, h),
            Obj::Array(items) => {
                out.push(b'[');
                for it in items {
                    out.push(b' ');
                    it.write(out);
                }
                out.extend_from_slice(b" ]");
            }
            Obj::Dict(entries) => {
                out.extend_from_slice(b"<<");
                for (k, v) in entries {
                    out.push(b' ');
                    write_name(out, k);
                    out.push(b' ');
                    v.write(out);
                }
                out.extend_from_slice(b" >>");
            }
            Obj::Ref(r) => out.extend_from_slice(r.to_string().as_bytes()),
            Obj::Raw(r) => out.extend_from_slice(r),
        }
    }

    /// Serializes the object into a new buffer.
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut v = Vec::new();
        self.write(&mut v);
        v
    }
}

/// Appends `/name`, escaping delimiters, whitespace and non-printable bytes
/// as `#xx` (PDF 32000-1:2008, §7.3.5).
pub fn write_name(out: &mut Vec<u8>, name: &str) {
    out.push(b'/');
    for &b in name.as_bytes() {
        let regular = (b'!'..=b'~').contains(&b) && !b"()<>[]{}/%#".contains(&b);
        if regular {
            out.push(b);
        } else {
            out.extend_from_slice(format!("#{b:02X}").as_bytes());
        }
    }
}

/// Appends a literal string `( … )`.
///
/// Backslashes are escaped; parentheses are left alone when they balance
/// (as in LuaTeX's `/PTEX.FullBanner (This is LuaHBTeX, … (TeX Live 2025))`)
/// and escaped otherwise. Control characters are written as octal escapes.
pub fn write_literal_string(out: &mut Vec<u8>, s: &[u8]) {
    // Find parentheses that do not balance.
    let mut unbalanced = vec![false; s.len()];
    let mut open = Vec::new();
    for (i, &b) in s.iter().enumerate() {
        match b {
            b'(' => open.push(i),
            b')' => {
                if open.pop().is_none() {
                    unbalanced[i] = true;
                }
            }
            _ => {}
        }
    }
    for i in open {
        unbalanced[i] = true;
    }
    out.push(b'(');
    for (i, &b) in s.iter().enumerate() {
        match b {
            b'\\' => out.extend_from_slice(b"\\\\"),
            b'(' | b')' if unbalanced[i] => {
                out.push(b'\\');
                out.push(b);
            }
            b'\n' => out.extend_from_slice(b"\\n"),
            b'\r' => out.extend_from_slice(b"\\r"),
            b'\t' => out.extend_from_slice(b"\\t"),
            0x00..=0x1f | 0x7f => out.extend_from_slice(format!("\\{b:03o}").as_bytes()),
            _ => out.push(b),
        }
    }
    out.push(b')');
}

/// Appends a hexadecimal string `<…>` in upper case.
pub fn write_hex_string(out: &mut Vec<u8>, s: &[u8]) {
    out.push(b'<');
    write_hex(out, s);
    out.push(b'>');
}

/// Appends the bytes of `s` as upper-case hexadecimal digits.
pub(crate) fn write_hex(out: &mut Vec<u8>, s: &[u8]) {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    for &b in s {
        out.push(HEX[(b >> 4) as usize]);
        out.push(HEX[(b & 15) as usize]);
    }
}

/// Appends a 16-bit value as four upper-case hexadecimal digits.
pub(crate) fn write_hex16(out: &mut Vec<u8>, v: u16) {
    write_hex(out, &v.to_be_bytes());
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(o: &Obj) -> String {
        String::from_utf8(o.to_bytes()).unwrap()
    }

    #[test]
    fn luatex_layout() {
        let page = Obj::Dict(vec![
            ("Type".into(), Obj::name("Page")),
            ("Contents".into(), Obj::Ref(ObjRef(3))),
            (
                "MediaBox".into(),
                Obj::Array(vec![
                    Obj::Int(0),
                    Obj::Int(0),
                    Obj::Fixed {
                        value: 595276,
                        digits: 3,
                    },
                    Obj::Fixed {
                        value: 841890,
                        digits: 3,
                    },
                ]),
            ),
        ]);
        assert_eq!(
            s(&page),
            "<< /Type /Page /Contents 3 0 R /MediaBox [ 0 0 595.276 841.89 ] >>"
        );
        assert_eq!(s(&Obj::Array(vec![])), "[ ]");
        assert_eq!(s(&Obj::Dict(vec![])), "<< >>");
    }

    #[test]
    fn strings_and_names() {
        assert_eq!(
            s(&Obj::str(
                "This is LuaHBTeX, Version 1.22.0 (TeX Live 2025/Debian)"
            )),
            "(This is LuaHBTeX, Version 1.22.0 (TeX Live 2025/Debian))"
        );
        assert_eq!(s(&Obj::str("a)b(")), "(a\\)b\\()");
        assert_eq!(s(&Obj::str("a\\b")), "(a\\\\b)");
        assert_eq!(s(&Obj::name("A B#")), "/A#20B#23");
        assert_eq!(s(&Obj::Hex(vec![0x98, 0xdc])), "<98DC>");
    }
}
