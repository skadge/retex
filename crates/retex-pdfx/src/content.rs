//! Content streams as operands and operators, to change and write again
//! (ISO 32000-1, §7.8.2).

use retex_image::pdf::Object;
use retex_image::pdf::object::{Lexer, is_delim, is_white};

use crate::table::serialize;

/// A piece of a content stream.
#[derive(Clone, Debug, PartialEq)]
pub enum Token {
    /// An operand.
    Operand(Object),
    /// An operator (`cm`, `Do`, `'`…).
    Op(Vec<u8>),
    /// An inline image: its dictionary entries (`BI` … `ID`, as written)
    /// and its data (`ID` … `EI`).
    InlineImage { dict: Vec<u8>, data: Vec<u8> },
}

/// The tokens of content stream `data`. Unreadable bytes are skipped.
pub fn parse(data: &[u8]) -> Vec<Token> {
    let mut out = Vec::new();
    let mut pos = 0;
    while pos < data.len() {
        let c = data[pos];
        if is_white(c) {
            pos += 1;
            continue;
        }
        if c == b'%' {
            while pos < data.len() && data[pos] != b'\n' && data[pos] != b'\r' {
                pos += 1;
            }
            continue;
        }
        let starts_object =
            matches!(c, b'/' | b'(' | b'<' | b'[' | b'+' | b'-' | b'.') || c.is_ascii_digit();
        if starts_object {
            let mut lx = Lexer::new(data, pos);
            match lx.object() {
                Ok(o) => {
                    out.push(Token::Operand(o));
                    pos = lx.pos.max(pos + 1);
                }
                Err(_) => pos += 1,
            }
            continue;
        }
        if is_delim(c) {
            // A stray delimiter (`]`, `>`, `)`, `}`, `{`).
            pos += 1;
            continue;
        }
        let start = pos;
        while pos < data.len() && !is_white(data[pos]) && !is_delim(data[pos]) {
            pos += 1;
        }
        let op = &data[start..pos];
        match op {
            b"true" => out.push(Token::Operand(Object::Bool(true))),
            b"false" => out.push(Token::Operand(Object::Bool(false))),
            b"null" => out.push(Token::Operand(Object::Null)),
            b"BI" => {
                let (tok, end) = inline_image(data, pos);
                out.push(tok);
                pos = end;
            }
            _ => out.push(Token::Op(op.to_vec())),
        }
    }
    out
}

/// The inline image whose `BI` ends at `pos`: the token and where it ends.
fn inline_image(data: &[u8], pos: usize) -> (Token, usize) {
    let find = |from: usize, pat: &[u8]| {
        data.get(from..)?
            .windows(pat.len())
            .position(|w| w == pat)
            .map(|i| from + i)
    };
    // The dictionary ends at ` ID` followed by one white-space byte.
    let mut id = pos;
    loop {
        match find(id, b"ID") {
            Some(i)
                if i > 0
                    && is_white(data[i - 1])
                    && data.get(i + 2).is_some_and(|&b| is_white(b)) =>
            {
                id = i;
                break;
            }
            Some(i) => id = i + 2,
            None => return (Token::Op(b"BI".to_vec()), data.len()),
        }
    }
    let dict = data[pos..id].to_vec();
    let start = id + 3;
    // The data ends at white space, `EI`, and white space or the end.
    let mut at = start;
    let end = loop {
        match find(at, b"EI") {
            Some(i)
                if i > start
                    && is_white(data[i - 1])
                    && data.get(i + 2).is_none_or(|&b| is_white(b) || is_delim(b)) =>
            {
                break i;
            }
            Some(i) => at = i + 2,
            None => break data.len(),
        }
    };
    let data_end = end.saturating_sub(1).max(start);
    (
        Token::InlineImage {
            dict,
            data: data[start..data_end].to_vec(),
        },
        (end + 2).min(data.len()),
    )
}

/// `tokens` as a content stream.
pub fn write(tokens: &[Token]) -> Vec<u8> {
    let mut out = Vec::new();
    for t in tokens {
        match t {
            Token::Operand(o) => {
                serialize(o, &mut out);
                out.push(b' ');
            }
            Token::Op(op) => {
                out.extend_from_slice(op);
                out.push(b'\n');
            }
            Token::InlineImage { dict, data } => {
                out.extend_from_slice(b"BI");
                out.extend_from_slice(dict);
                out.extend_from_slice(b"ID ");
                out.extend_from_slice(data);
                out.extend_from_slice(b"\nEI\n");
            }
        }
    }
    out
}

/// The numbers among `operands` (all of them must be numbers).
pub fn numbers(operands: &[Token]) -> Option<Vec<f64>> {
    operands
        .iter()
        .map(|t| match t {
            Token::Operand(o) => o.as_f64(),
            _ => None,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn content_streams_read_and_written_again() {
        let src = b"q 1 0 0 1 2 3 cm /Im1 Do Q\nBT /F1 9 Tf [<0015>-140<0009>]TJ ET\n\
                    0.1 .5 1 rg BI /W 1 /H 1 /CS /G /BPC 8 ID \xff\nEI Q";
        let t = parse(src);
        assert_eq!(t[0], Token::Op(b"q".to_vec()));
        assert_eq!(t[8], Token::Operand(Object::Name(b"Im1".to_vec())));
        assert!(matches!(&t[t.len() - 2], Token::InlineImage { data, .. } if data == b"\xff"));
        assert_eq!(parse(&write(&t)), t);
    }
}
