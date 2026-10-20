//! Content streams as operations: operands and an operator.

use retex_image::pdf::object::{Lexer, Object, is_delim, is_white};

/// One operation of a content stream.
#[derive(Debug)]
pub struct Op {
    /// The operands, in order.
    pub args: Vec<Object>,
    /// The operator.
    pub op: Vec<u8>,
}

/// The operations of `data`. Inline images (`BI` … `ID` … `EI`) are
/// skipped; a syntax error ends the stream, as viewers do.
pub fn parse(data: &[u8]) -> Vec<Op> {
    let mut ops = Vec::new();
    let mut args = Vec::new();
    let mut lx = Lexer::new(data, 0);
    loop {
        lx.skip_ws();
        let Some(&b) = data.get(lx.pos) else {
            break;
        };
        let operand =
            matches!(b, b'/' | b'(' | b'<' | b'[' | b'+' | b'-' | b'.') || b.is_ascii_digit();
        if operand {
            match lx.object() {
                Ok(o) => args.push(o),
                Err(_) => break,
            }
            continue;
        }
        if is_delim(b) {
            // A stray delimiter (`]`, `)`, `>`, `{`, `}`).
            lx.pos += 1;
            continue;
        }
        let start = lx.pos;
        while let Some(&c) = data.get(lx.pos) {
            if is_white(c) || is_delim(c) {
                break;
            }
            lx.pos += 1;
        }
        let op = data[start..lx.pos].to_vec();
        match op.as_slice() {
            b"true" => args.push(Object::Bool(true)),
            b"false" => args.push(Object::Bool(false)),
            b"null" => args.push(Object::Null),
            b"BI" => {
                // Skip to `EI` after the data.
                let rest = &data[lx.pos..];
                let end = rest
                    .windows(4)
                    .position(|w| {
                        is_white(w[0]) && &w[1..3] == b"EI" && (is_white(w[3]) || is_delim(w[3]))
                    })
                    .map_or(rest.len(), |i| i + 3);
                lx.pos += end;
                ops.push(Op {
                    args: std::mem::take(&mut args),
                    op: b"BI".to_vec(),
                });
            }
            _ => ops.push(Op {
                args: std::mem::take(&mut args),
                op,
            }),
        }
    }
    ops
}

/// The bytes of a string object: `(…)` with its escapes, or `<…>` hex.
pub fn string_bytes(raw: &[u8]) -> Vec<u8> {
    if let Some(hex) = raw.strip_prefix(b"<") {
        let hex = hex.strip_suffix(b">").unwrap_or(hex);
        let digits: Vec<u8> = hex
            .iter()
            .filter_map(|&c| (c as char).to_digit(16).map(|d| d as u8))
            .collect();
        return digits
            .chunks(2)
            .map(|p| p[0] << 4 | p.get(1).copied().unwrap_or(0))
            .collect();
    }
    let body = raw.strip_prefix(b"(").unwrap_or(raw);
    let body = body.strip_suffix(b")").unwrap_or(body);
    let mut out = Vec::with_capacity(body.len());
    let mut i = 0;
    while i < body.len() {
        let c = body[i];
        i += 1;
        if c != b'\\' {
            if c == b'\r' {
                // An end of line in a string is a line feed.
                out.push(b'\n');
                if body.get(i) == Some(&b'\n') {
                    i += 1;
                }
            } else {
                out.push(c);
            }
            continue;
        }
        let Some(&e) = body.get(i) else {
            break;
        };
        i += 1;
        match e {
            b'n' => out.push(b'\n'),
            b'r' => out.push(b'\r'),
            b't' => out.push(b'\t'),
            b'b' => out.push(8),
            b'f' => out.push(12),
            b'\r' => {
                if body.get(i) == Some(&b'\n') {
                    i += 1;
                }
            }
            b'\n' => {}
            b'0'..=b'7' => {
                let mut v = u32::from(e - b'0');
                for _ in 0..2 {
                    match body.get(i) {
                        Some(&d @ b'0'..=b'7') => {
                            v = v * 8 + u32::from(d - b'0');
                            i += 1;
                        }
                        _ => break,
                    }
                }
                out.push(v as u8);
            }
            other => out.push(other),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn operations() {
        let ops = parse(b"q 1 0 0 1 10 20 cm /F1 9.96 Tf [(A)-120(B)]TJ 0 g\nBI /W 1 ID xyz EI Q");
        let names: Vec<&[u8]> = ops.iter().map(|o| o.op.as_slice()).collect();
        assert_eq!(names, [&b"q"[..], b"cm", b"Tf", b"TJ", b"g", b"BI", b"Q"]);
        assert_eq!(ops[1].args.len(), 6);
        assert_eq!(ops[2].args[0], Object::Name(b"F1".to_vec()));
    }

    #[test]
    fn strings() {
        assert_eq!(string_bytes(b"(a\\(b\\)\\101\\n)"), b"a(b)A\n");
        assert_eq!(string_bytes(b"<41 42 4>"), b"AB@");
    }
}
