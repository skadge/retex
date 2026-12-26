//! Names with bytes from 0x80 on in Lua code. LuaTeX's Lua takes these
//! bytes for letters (luaquotes writes `{ “ = 0x22 }`), the Lua that retex
//! is built with does not: such names are rewritten before the code is
//! compiled. A field's name becomes the equivalent string key; a variable
//! gets an ASCII name made of its bytes.
//!
//! Not rewritten to the same meaning: a global variable of such a name read
//! through `_G`, and the methods `a:é()` when also read as fields. The
//! statement `function a.é()` remains a syntax error. Code that Lua itself
//! compiles (`load`, `dofile`, `loadfile`) is not rewritten.

use std::borrow::Cow;

/// What the tokenizer keeps of the token before.
#[derive(Clone, Copy, PartialEq)]
enum Token {
    Dot,
    /// `{`, `,` or `;`, after which a field of a table can stand.
    FieldStart,
    Other,
}

/// `code` with its names in ASCII (borrowed if they are already, or if the
/// code is compiled: such chunks begin with the escape character).
pub(crate) fn ascii_names(code: &[u8]) -> Cow<'_, [u8]> {
    if code.is_ascii() || code.first() == Some(&0x1b) {
        return Cow::Borrowed(code);
    }
    let mut out = Vec::new();
    // The code up to `copied` is in `out`.
    let mut copied = 0;
    let mut last = Token::Other;
    let mut dot = 0;
    // The open brackets and blocks: whether each is a table's.
    let mut open: Vec<bool> = Vec::new();
    let mut i = 0;
    while let Some(&b) = code.get(i) {
        let start = i;
        i = match b {
            _ if b.is_ascii_whitespace() => {
                i += 1;
                continue;
            }
            b'-' if code.get(i + 1) == Some(&b'-') => {
                i = comment_end(code, i + 2);
                continue;
            }
            b'"' | b'\'' => string_end(code, i),
            b'[' => long_bracket_end(code, i).unwrap_or(i + 1),
            b'.' => i + code[i..].iter().take_while(|&&b| b == b'.').count(),
            b'0'..=b'9' => word_end(code, i),
            _ if is_letter(b) => word_end(code, i),
            _ => i + 1,
        };
        let token = &code[start..i];
        let before = std::mem::replace(&mut last, Token::Other);
        match token {
            b"." => {
                last = Token::Dot;
                dot = start;
            }
            b"{" => {
                open.push(true);
                last = Token::FieldStart;
            }
            b"," | b";" => last = Token::FieldStart,
            b"function" | b"if" | b"do" | b"repeat" => open.push(false),
            b"end" | b"until" | b"}" => {
                open.pop();
            }
            _ if !token.is_ascii() && is_letter(b) => {
                let in_table = open.last() == Some(&true) && before == Token::FieldStart;
                let (from, key) = if before == Token::Dot {
                    (dot, true)
                } else {
                    (start, in_table && assigned(code, i))
                };
                out.extend_from_slice(&code[copied..from]);
                if key {
                    out.extend_from_slice(b"[\"");
                    out.extend_from_slice(token);
                    out.extend_from_slice(b"\"]");
                } else {
                    out.extend_from_slice(b"_u");
                    for b in token {
                        out.extend_from_slice(format!("{b:02X}").as_bytes());
                    }
                }
                copied = i;
            }
            _ => {}
        }
    }
    if copied == 0 {
        return Cow::Borrowed(code);
    }
    out.extend_from_slice(&code[copied..]);
    Cow::Owned(out)
}

fn is_letter(b: u8) -> bool {
    b.is_ascii_alphabetic() || b == b'_' || b >= 0x80
}

fn word_end(code: &[u8], i: usize) -> usize {
    let len = code[i..]
        .iter()
        .take_while(|&&b| is_letter(b) || b.is_ascii_digit())
        .count();
    i + len
}

/// Whether an assignment's `=` follows at `i`.
fn assigned(code: &[u8], i: usize) -> bool {
    let rest = code[i..].trim_ascii_start();
    rest.first() == Some(&b'=') && rest.get(1) != Some(&b'=')
}

/// The end of the quoted string at `i` (or of its line, if it has none).
fn string_end(code: &[u8], i: usize) -> usize {
    let mut j = i + 1;
    while let Some(&b) = code.get(j) {
        match b {
            b'\\' => j += 1,
            b'\n' => return j,
            _ if b == code[i] => return j + 1,
            _ => {}
        }
        j += 1;
    }
    code.len()
}

/// The end of the long string at `i`, if one begins there.
fn long_bracket_end(code: &[u8], i: usize) -> Option<usize> {
    let level = code
        .get(i + 1..)?
        .iter()
        .take_while(|&&b| b == b'=')
        .count();
    let begin = i + level + 2;
    if code.get(i) != Some(&b'[') || code.get(begin - 1) != Some(&b'[') {
        return None;
    }
    let mut close = vec![b'='; level + 2];
    close[0] = b']';
    close[level + 1] = b']';
    let len = code[begin..]
        .windows(close.len())
        .position(|w| w == close)
        .map_or(code.len() - begin, |n| n + close.len());
    Some(begin + len)
}

/// The end of the comment whose text starts at `i`.
fn comment_end(code: &[u8], i: usize) -> usize {
    long_bracket_end(code, i).unwrap_or_else(|| {
        let rest = code.get(i..).unwrap_or(&[]);
        i + rest.iter().position(|&b| b == b'\n').unwrap_or(rest.len())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(code: &str) -> String {
        String::from_utf8(ascii_names(code.as_bytes()).into_owned()).unwrap()
    }

    #[test]
    fn fields_become_keys() {
        assert_eq!(
            names("t = { “ = 1, ”=2 }"),
            "t = { [\"“\"] = 1, [\"”\"]=2 }"
        );
        assert_eq!(names("return t.é + t . é"), "return t[\"é\"] + t [\"é\"]");
        assert_eq!(names("a..é"), "a.._uC3A9");
    }

    #[test]
    fn variables_get_ascii_names() {
        assert_eq!(names("local a, é = 1, 2"), "local a, _uC3A9 = 1, 2");
        assert_eq!(names("{ é, é == 1 }"), "{ _uC3A9, _uC3A9 == 1 }");
        let f = "{ function() x = 1; é = 2 end, é = 3 }";
        assert_eq!(
            names(f),
            "{ function() x = 1; _uC3A9 = 2 end, [\"é\"] = 3 }"
        );
    }

    #[test]
    fn strings_and_comments_stay() {
        for code in [
            "x = 'é' .. \"\\\"é\" -- é\ny = 1",
            "x = [[é]] .. [=[ ]] é]=] --[[ é ]] y = 1",
            "x = 'é",
            "--é",
            "--[==[é",
            "[=é",
        ] {
            let same = matches!(ascii_names(code.as_bytes()), Cow::Borrowed(_));
            assert!(same || code == "[=é", "{code}");
        }
    }

    #[test]
    fn compiled_code_stays() {
        let code = b"\x1bLuaS\x00\x19\x93\r\n\x1a\n\x04\x08 \xc3\xa9";
        assert!(matches!(ascii_names(code), Cow::Borrowed(c) if c == code));
    }

    #[test]
    fn any_bytes_are_taken() {
        for code in [
            &b"\xff"[..],
            b"[",
            b"[=",
            b"'\\",
            b"--",
            b"\x80.",
            b".\x80",
            b"}\x80{",
        ] {
            ascii_names(code);
        }
    }
}
