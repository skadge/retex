//! Content streams as operations: operands and an operator.

use retex_pdf_reader::object::{Lexer, Object, is_delim, is_white};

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
    fn strings() {}
}
