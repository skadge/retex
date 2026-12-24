//! The value of PDF strings (ISO 32000-2:2020, §7.3.4 and §7.9.2), which
//! [`Object`](crate::Object) keeps as written in the file.

/// The bytes of a string object ([`Object::String`](crate::Object::String)),
/// written `(…)` with escapes or `<…>` in hexadecimal.
pub fn bytes(raw: &[u8]) -> Vec<u8> {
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

/// The text of a string object: UTF-16BE or UTF-8 after a byte order
/// mark, PDFDocEncoding (taken as Latin-1) otherwise.
pub fn text(raw: &[u8]) -> String {
    let b = bytes(raw);
    if let Some(u) = b.strip_prefix(&[0xfe, 0xff]) {
        let units: Vec<u16> = u
            .chunks_exact(2)
            .map(|c| u16::from_be_bytes([c[0], c[1]]))
            .collect();
        String::from_utf16_lossy(&units)
    } else if let Some(u) = b.strip_prefix(&[0xef, 0xbb, 0xbf]) {
        String::from_utf8_lossy(u).into_owned()
    } else {
        b.iter().map(|&c| char::from(c)).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_of_strings() {
        assert_eq!(bytes(b"(en)"), b"en");
        assert_eq!(bytes(b"(a\\(b\\)\\101\\n)"), b"a(b)A\n");
        assert_eq!(bytes(b"<41 42 4>"), b"AB@");
        assert_eq!(bytes(b"<FEFF0066>"), [0xfe, 0xff, 0, 0x66]);
        // A line break after a backslash is no part of the string.
        assert_eq!(bytes(b"(a\\\r\nb\\\nc)"), b"abc");
        // An unescaped end of line is a line feed, however it is written.
        assert_eq!(bytes(b"(a\r\nb\rc\nd)"), b"a\nb\nc\nd");
        assert_eq!(bytes(b"(a\\"), b"a");
        assert_eq!(bytes(b""), b"");
    }

    #[test]
    fn text_of_strings() {
        assert_eq!(text(b"(a\\(b\\) \\303\\251)"), "a(b) \u{c3}\u{a9}");
        assert_eq!(text(b"<FEFF00E9>"), "é");
        assert_eq!(text(b"(\\376\\377\\000A)"), "A");
        assert_eq!(text(b"(\xef\xbb\xbf\xc3\xa9)"), "é");
    }
}
