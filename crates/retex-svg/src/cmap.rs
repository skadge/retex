//! ToUnicode CMaps: character codes to Unicode text.

use std::collections::HashMap;

/// A ToUnicode map.
#[derive(Debug, Default, Clone)]
pub struct ToUnicode {
    /// Code (with its length in bytes) to text.
    pub map: HashMap<(u32, u8), String>,
    /// The code lengths of the code space, longest first.
    pub lengths: Vec<u8>,
}

fn hex_bytes(tok: &[u8]) -> Option<Vec<u8>> {
    let inner = tok.strip_prefix(b"<")?.strip_suffix(b">")?;
    let digits: Vec<u8> = inner
        .iter()
        .filter_map(|&c| (c as char).to_digit(16).map(|d| d as u8))
        .collect();
    Some(
        digits
            .chunks(2)
            .map(|p| p[0] << 4 | p.get(1).copied().unwrap_or(0))
            .collect(),
    )
}

fn code_of(b: &[u8]) -> (u32, u8) {
    (
        b.iter().fold(0u32, |a, &x| a << 8 | u32::from(x)),
        b.len() as u8,
    )
}

/// UTF-16BE bytes as text.
pub fn utf16(b: &[u8]) -> String {
    let units: Vec<u16> = b
        .chunks(2)
        .map(|p| u16::from(p[0]) << 8 | u16::from(p.get(1).copied().unwrap_or(0)))
        .collect();
    String::from_utf16_lossy(&units)
}

/// The tokens of a CMap: `<hex>`, `[`, `]` and words.
fn tokens(data: &[u8]) -> Vec<&[u8]> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < data.len() {
        let c = data[i];
        if c.is_ascii_whitespace() {
            i += 1;
        } else if c == b'%' {
            while i < data.len() && data[i] != b'\n' && data[i] != b'\r' {
                i += 1;
            }
        } else if c == b'<' {
            let start = i;
            while i < data.len() && data[i] != b'>' {
                i += 1;
            }
            i = (i + 1).min(data.len());
            out.push(&data[start..i]);
        } else if c == b'[' || c == b']' {
            out.push(&data[i..=i]);
            i += 1;
        } else {
            let start = i;
            while i < data.len() && !data[i].is_ascii_whitespace() && !b"<[]".contains(&data[i]) {
                i += 1;
            }
            out.push(&data[start..i]);
        }
    }
    out
}

impl ToUnicode {
    /// Parses a CMap stream's data.
    pub fn parse(data: &[u8]) -> ToUnicode {
        let t = tokens(data);
        let mut m = ToUnicode::default();
        let mut i = 0;
        while i < t.len() {
            match t[i] {
                b"begincodespacerange" => {
                    i += 1;
                    while i + 1 < t.len() && t[i] != b"endcodespacerange" {
                        if let Some(lo) = hex_bytes(t[i]) {
                            let n = lo.len() as u8;
                            if !m.lengths.contains(&n) {
                                m.lengths.push(n);
                            }
                        }
                        i += 2;
                    }
                }
                b"beginbfchar" => {
                    i += 1;
                    while i + 1 < t.len() && t[i] != b"endbfchar" {
                        if let (Some(c), Some(u)) = (hex_bytes(t[i]), hex_bytes(t[i + 1])) {
                            m.map.insert(code_of(&c), utf16(&u));
                        }
                        i += 2;
                    }
                }
                b"beginbfrange" => {
                    i += 1;
                    while i + 2 < t.len() && t[i] != b"endbfrange" {
                        let (Some(lo), Some(hi)) = (hex_bytes(t[i]), hex_bytes(t[i + 1])) else {
                            i += 1;
                            continue;
                        };
                        let ((lo_c, n), (hi_c, _)) = (code_of(&lo), code_of(&hi));
                        if t[i + 2] == b"[" {
                            let mut j = i + 3;
                            let mut c = lo_c;
                            while j < t.len() && t[j] != b"]" {
                                if let Some(u) = hex_bytes(t[j]) {
                                    m.map.insert((c, n), utf16(&u));
                                }
                                c += 1;
                                j += 1;
                            }
                            i = j + 1;
                        } else {
                            if let Some(u) = hex_bytes(t[i + 2])
                                && hi_c >= lo_c
                                && hi_c - lo_c < 65536
                            {
                                for (k, c) in (lo_c..=hi_c).enumerate() {
                                    // The last UTF-16 unit counts up.
                                    let mut v = u.clone();
                                    if v.len() >= 2 {
                                        let l = v.len();
                                        let last = (u16::from(v[l - 2]) << 8 | u16::from(v[l - 1]))
                                            .wrapping_add(k as u16);
                                        v[l - 2] = (last >> 8) as u8;
                                        v[l - 1] = last as u8;
                                    }
                                    m.map.insert((c, n), utf16(&v));
                                }
                            }
                            i += 3;
                        }
                    }
                }
                _ => i += 1,
            }
        }
        m.lengths.sort_by(|a, b| b.cmp(a));
        m
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranges_and_chars() {
        let m = ToUnicode::parse(
            b"1 begincodespacerange <0000> <FFFF> endcodespacerange\n\
              2 beginbfchar <0003> <0020> <0010> <00660066> endbfchar\n\
              2 beginbfrange <0041> <0043> <0061> <0050> <0051> [<00E9> <00E8>] endbfrange",
        );
        assert_eq!(m.map[&(3, 2)], " ");
        assert_eq!(m.map[&(0x10, 2)], "ff");
        assert_eq!(m.map[&(0x42, 2)], "b");
        assert_eq!(m.map[&(0x51, 2)], "è");
        assert_eq!(m.lengths, [2]);
    }
}
