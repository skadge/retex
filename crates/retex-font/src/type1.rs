//! Type 1 font programs (`.pfb`, `.pfa`, and the `/FontFile` streams of PDF
//! files): their header, charstrings and subsets, and Adobe's standard
//! encoding.

use std::collections::{BTreeSet, HashMap};

/// A Type 1 font program.
#[derive(Clone, Debug)]
pub struct Type1 {
    /// The clear-text part.
    pub clear: Vec<u8>,
    /// The eexec-encrypted part (binary).
    pub encrypted: Vec<u8>,
    /// `/FontName`.
    pub font_name: String,
    /// `/FontBBox`.
    pub bbox: [i32; 4],
    /// `/ItalicAngle`.
    pub italic_angle: f64,
    /// `/StdVW` from the private dictionary (0 if absent).
    pub stem_v: i32,
    /// The built-in encoding (`/Encoding` array entries), if any.
    pub builtin: Vec<Option<String>>,
}

/// Decrypts eexec data (key 55665).
pub fn eexec_decrypt(data: &[u8]) -> Vec<u8> {
    let mut r: u16 = 55665;
    data.iter()
        .map(|&c| {
            let p = c ^ (r >> 8) as u8;
            r = (u16::from(c).wrapping_add(r))
                .wrapping_mul(52845)
                .wrapping_add(22719);
            p
        })
        .collect()
}

fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

fn token_after<'a>(text: &'a str, key: &str) -> Option<&'a str> {
    let i = text.find(key)? + key.len();
    Some(text[i..].trim_start())
}

impl Type1 {
    /// Parses a `.pfb` (segmented) or `.pfa` (hex) font.
    pub fn parse(data: &[u8]) -> Option<Type1> {
        let (clear, encrypted) = if data.first() == Some(&0x80) {
            let mut clear = Vec::new();
            let mut enc = Vec::new();
            let mut pos = 0;
            while pos + 6 <= data.len() && data[pos] == 0x80 {
                let kind = data[pos + 1];
                if kind == 3 {
                    break;
                }
                let len = u32::from_le_bytes([
                    data[pos + 2],
                    data[pos + 3],
                    data[pos + 4],
                    data[pos + 5],
                ]) as usize;
                let seg = data.get(pos + 6..pos + 6 + len)?;
                // The first ASCII segment is the clear text; later ASCII
                // segments are the zeros trailer, which is dropped.
                match kind {
                    1 if enc.is_empty() => clear.extend_from_slice(seg),
                    2 => enc.extend_from_slice(seg),
                    _ => {}
                }
                pos += 6 + len;
            }
            (clear, enc)
        } else {
            // PFA: clear text up to "eexec", then hex.
            let i = find(data, b"eexec")? + 5;
            let clear = data[..i].to_vec();
            let mut enc = Vec::new();
            let mut hi: Option<u8> = None;
            let end = find(&data[i..], b"cleartomark").map_or(data.len(), |e| i + e);
            for &c in &data[i..end] {
                let v = match c {
                    b'0'..=b'9' => c - b'0',
                    b'a'..=b'f' => c - b'a' + 10,
                    b'A'..=b'F' => c - b'A' + 10,
                    _ => continue,
                };
                match hi.take() {
                    Some(h) => enc.push(h << 4 | v),
                    None => hi = Some(v),
                }
            }
            // Drop the trailing zeros of the encrypted part.
            while enc.last() == Some(&0) {
                enc.pop();
            }
            (clear, enc)
        };
        Type1::from_parts(clear, encrypted)
    }

    /// A font from its clear-text part and its binary eexec-encrypted part
    /// (the two parts of a PDF `/FontFile` stream, `/Length1` and
    /// `/Length2` bytes long).
    pub fn from_parts(clear: Vec<u8>, encrypted: Vec<u8>) -> Option<Type1> {
        let text = String::from_utf8_lossy(&clear).into_owned();
        let font_name = token_after(&text, "/FontName")?
            .trim_start_matches('/')
            .split(|c: char| c.is_whitespace() || c == '/')
            .next()?
            .to_owned();
        let bbox = token_after(&text, "/FontBBox")
            .map(|t| {
                let t = t.trim_start_matches(['{', '[']);
                let v: Vec<i32> = t
                    .split(|c: char| c.is_whitespace() || c == '}' || c == ']')
                    .filter(|s| !s.is_empty())
                    .take(4)
                    .filter_map(|s| s.parse::<f64>().ok().map(|f| f.round() as i32))
                    .collect();
                if v.len() == 4 {
                    [v[0], v[1], v[2], v[3]]
                } else {
                    [0; 4]
                }
            })
            .unwrap_or([0; 4]);
        let italic_angle = token_after(&text, "/ItalicAngle")
            .and_then(|t| t.split_whitespace().next()?.parse().ok())
            .unwrap_or(0.0);
        let mut builtin = vec![None; 256];
        if text.contains("/Encoding StandardEncoding") {
            for (c, slot) in builtin.iter_mut().enumerate() {
                *slot = standard_encoding(c).map(str::to_owned);
            }
        } else {
            let mut rest = &text[..];
            while let Some(i) = rest.find("dup ") {
                rest = &rest[i + 4..];
                if let Some((c, n)) = encoding_entry(rest)
                    && c < 256
                {
                    builtin[c] = Some(n.to_owned());
                }
            }
        }
        let private = eexec_decrypt(&encrypted);
        let ptext = String::from_utf8_lossy(&private[4.min(private.len())..]);
        let stem_v = token_after(&ptext, "/StdVW")
            .and_then(|t| {
                t.trim_start_matches(['[', '{'])
                    .split(|c: char| c.is_whitespace() || c == ']' || c == '}')
                    .find(|s| !s.is_empty())?
                    .parse::<f64>()
                    .ok()
            })
            .map_or(0, |v| v.round() as i32);
        Some(Type1 {
            clear,
            encrypted,
            font_name,
            bbox,
            italic_angle,
            stem_v,
            builtin,
        })
    }
}

/// Parses `<code> /<name> put` (what follows `dup ` in a built-in
/// encoding); the name may follow the code without a space, as in
/// `dup 0/degree put` (newtx fonts).
fn encoding_entry(s: &str) -> Option<(usize, &str)> {
    let s = s.trim_start();
    let digits = s.find(|c: char| !c.is_ascii_digit()).unwrap_or(s.len());
    let code = s[..digits].parse().ok()?;
    let s = s[digits..].trim_start().strip_prefix('/')?;
    let end = s
        .find(|c: char| c.is_whitespace() || "/[]{}()<>%".contains(c))
        .unwrap_or(s.len());
    let (name, rest) = s.split_at(end);
    rest.trim_start().starts_with("put").then_some((code, name))
}

/// Encrypts eexec data (key 55665), the inverse of [`eexec_decrypt`].
pub fn eexec_encrypt(plain: &[u8]) -> Vec<u8> {
    let mut r: u16 = 55665;
    plain
        .iter()
        .map(|&p| {
            let c = p ^ (r >> 8) as u8;
            r = (u16::from(c).wrapping_add(r))
                .wrapping_mul(52845)
                .wrapping_add(22719);
            c
        })
        .collect()
}

/// Decrypts a charstring (key 4330) and drops its `lenIV` leading bytes.
fn charstring_decrypt(data: &[u8], len_iv: usize) -> Vec<u8> {
    let mut r: u16 = 4330;
    let plain: Vec<u8> = data
        .iter()
        .map(|&c| {
            let p = c ^ (r >> 8) as u8;
            r = (u16::from(c).wrapping_add(r))
                .wrapping_mul(52845)
                .wrapping_add(22719);
            p
        })
        .collect();
    plain.get(len_iv..).map(<[u8]>::to_vec).unwrap_or_default()
}

/// The accent and base characters of a `seac` charstring (codes in the
/// standard encoding), if it is one.
fn seac_components(cs: &[u8]) -> Option<(usize, usize)> {
    let mut stack: Vec<i32> = Vec::new();
    let mut i = 0;
    while i < cs.len() {
        let v = cs[i];
        match v {
            32..=246 => {
                stack.push(i32::from(v) - 139);
                i += 1;
            }
            247..=250 => {
                stack.push((i32::from(v) - 247) * 256 + i32::from(*cs.get(i + 1)?) + 108);
                i += 2;
            }
            251..=254 => {
                stack.push(-(i32::from(v) - 251) * 256 - i32::from(*cs.get(i + 1)?) - 108);
                i += 2;
            }
            255 => {
                let b = cs.get(i + 1..i + 5)?;
                stack.push(i32::from_be_bytes([b[0], b[1], b[2], b[3]]));
                i += 5;
            }
            12 => {
                if cs.get(i + 1) == Some(&6) && stack.len() >= 5 {
                    let n = stack.len();
                    return Some((stack[n - 1] as usize, stack[n - 2] as usize));
                }
                stack.clear();
                i += 2;
            }
            _ => {
                stack.clear();
                i += 1;
            }
        }
    }
    None
}

/// The standard encoding's names for codes 32–255 (from the PostScript
/// Language Reference, appendix E), as used by `seac`.
/// The glyph name of `code` in Adobe's StandardEncoding.
pub fn standard_encoding_name(code: usize) -> Option<&'static str> {
    standard_encoding(code)
}

fn standard_encoding(code: usize) -> Option<&'static str> {
    const LOW: [&str; 95] = [
        "space",
        "exclam",
        "quotedbl",
        "numbersign",
        "dollar",
        "percent",
        "ampersand",
        "quoteright",
        "parenleft",
        "parenright",
        "asterisk",
        "plus",
        "comma",
        "hyphen",
        "period",
        "slash",
        "zero",
        "one",
        "two",
        "three",
        "four",
        "five",
        "six",
        "seven",
        "eight",
        "nine",
        "colon",
        "semicolon",
        "less",
        "equal",
        "greater",
        "question",
        "at",
        "A",
        "B",
        "C",
        "D",
        "E",
        "F",
        "G",
        "H",
        "I",
        "J",
        "K",
        "L",
        "M",
        "N",
        "O",
        "P",
        "Q",
        "R",
        "S",
        "T",
        "U",
        "V",
        "W",
        "X",
        "Y",
        "Z",
        "bracketleft",
        "backslash",
        "bracketright",
        "asciicircum",
        "underscore",
        "quoteleft",
        "a",
        "b",
        "c",
        "d",
        "e",
        "f",
        "g",
        "h",
        "i",
        "j",
        "k",
        "l",
        "m",
        "n",
        "o",
        "p",
        "q",
        "r",
        "s",
        "t",
        "u",
        "v",
        "w",
        "x",
        "y",
        "z",
        "braceleft",
        "bar",
        "braceright",
        "asciitilde",
    ];
    const HIGH: [(usize, &str); 54] = [
        (161, "exclamdown"),
        (162, "cent"),
        (163, "sterling"),
        (164, "fraction"),
        (165, "yen"),
        (166, "florin"),
        (167, "section"),
        (168, "currency"),
        (169, "quotesingle"),
        (170, "quotedblleft"),
        (171, "guillemotleft"),
        (172, "guilsinglleft"),
        (173, "guilsinglright"),
        (174, "fi"),
        (175, "fl"),
        (177, "endash"),
        (178, "dagger"),
        (179, "daggerdbl"),
        (180, "periodcentered"),
        (182, "paragraph"),
        (183, "bullet"),
        (184, "quotesinglbase"),
        (185, "quotedblbase"),
        (186, "quotedblright"),
        (187, "guillemotright"),
        (188, "ellipsis"),
        (189, "perthousand"),
        (191, "questiondown"),
        (193, "grave"),
        (194, "acute"),
        (195, "circumflex"),
        (196, "tilde"),
        (197, "macron"),
        (198, "breve"),
        (199, "dotaccent"),
        (200, "dieresis"),
        (202, "ring"),
        (203, "cedilla"),
        (205, "hungarumlaut"),
        (206, "ogonek"),
        (207, "caron"),
        (208, "emdash"),
        (225, "AE"),
        (227, "ordfeminine"),
        (232, "Lslash"),
        (233, "Oslash"),
        (234, "OE"),
        (235, "ordmasculine"),
        (241, "ae"),
        (245, "dotlessi"),
        (248, "lslash"),
        (249, "oslash"),
        (250, "oe"),
        (251, "germandbls"),
    ];
    match code {
        32..=126 => Some(LOW[code - 32]),
        _ => HIGH.iter().find(|(c, _)| *c == code).map(|(_, n)| *n),
    }
}

// Subsetting, as LuaTeX does it (observed byte for byte on the font
// programs of a few dozen fonts: Computer Modern, Latin Modern, CM-Super,
// AMS, URW): the clear-text part and the private dictionary are rewritten
// line by line with their white space normalized; glyphs not kept are
// dropped, subroutines past the last one used are dropped and the unused
// ones below it become a bare `return`.

/// The lines of `b`, split at `\r\n`, `\r` or `\n`.
fn split_lines(b: &[u8]) -> Vec<&[u8]> {
    let mut out = Vec::new();
    let mut i = 0;
    let mut start = 0;
    while i < b.len() {
        match b[i] {
            b'\r' => {
                out.push(&b[start..i]);
                i += if b.get(i + 1) == Some(&b'\n') { 2 } else { 1 };
                start = i;
            }
            b'\n' => {
                out.push(&b[start..i]);
                i += 1;
                start = i;
            }
            _ => i += 1,
        }
    }
    out.push(&b[start..]);
    out
}

/// Runs of spaces and tabs collapsed to one space.
fn collapse_blanks(line: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(line.len());
    for &c in line {
        if c == b' ' || c == b'\t' {
            if out.last() != Some(&b' ') {
                out.push(b' ');
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// A text line normalized: blanks collapsed, no leading or trailing space.
fn norm_line(line: &[u8]) -> Vec<u8> {
    let mut l = collapse_blanks(line);
    while l.last() == Some(&b' ') {
        l.pop();
    }
    if l.first() == Some(&b' ') {
        l.remove(0);
    }
    l
}

/// What follows binary data up to the end of its line, normalized: blanks
/// collapsed, no trailing space, and no leading space when the data ends
/// with one.
fn norm_tail(post: &[u8], data: &[u8]) -> Vec<u8> {
    let post = if data.last() == Some(&b' ') {
        let n = post.iter().take_while(|&&c| c == b' ').count();
        &post[n..]
    } else {
        post
    };
    let mut l = collapse_blanks(post);
    while l.last() == Some(&b' ') {
        l.pop();
    }
    l
}

/// The built-in encoding entries (`dup <code> /<name> put`) in order.
fn builtin_entries(clear: &[u8]) -> Vec<(usize, String)> {
    let text = String::from_utf8_lossy(clear);
    let mut out = Vec::new();
    let mut rest = &text[..];
    while let Some(i) = rest.find("dup ") {
        rest = &rest[i + 4..];
        let digits = rest
            .find(|c: char| !c.is_ascii_digit())
            .unwrap_or(rest.len());
        if digits == 0 {
            continue;
        }
        let Ok(code) = rest[..digits].parse() else {
            continue;
        };
        let after = rest[digits..].strip_prefix(' ').unwrap_or(&rest[digits..]);
        let Some(name) = after.strip_prefix('/') else {
            continue;
        };
        let end = name.find(char::is_whitespace).unwrap_or(name.len());
        if name[end..].starts_with(" put") && end > 0 {
            out.push((code, name[..end].to_owned()));
        }
    }
    out
}

/// The clear-text part of a subset: `/FontName` tagged, `/UniqueID` after
/// the encoding dropped, a built-in encoding reduced to the kept glyphs
/// (sorted by name, each at its first code).
fn subset_clear(clear: &[u8], tagged: &str, glyphs: &BTreeSet<String>) -> Vec<u8> {
    let entries = builtin_entries(clear);
    let first_code = |g: &str| entries.iter().find(|(_, n)| n == g).map(|e| e.0);
    let mut out: Vec<Vec<u8>> = Vec::new();
    let (mut in_enc, mut seen_enc) = (false, false);
    for raw in split_lines(clear) {
        let mut l = norm_line(raw);
        if l.is_empty() {
            continue;
        }
        if l.starts_with(b"/FontName")
            && let Some(slash) = l[9..].iter().position(|&c| c == b'/').map(|p| p + 9)
            && l[9..slash].iter().all(u8::is_ascii_whitespace)
        {
            let end = l[slash..]
                .iter()
                .position(u8::is_ascii_whitespace)
                .map_or(l.len(), |p| p + slash);
            let mut n = b"/FontName /".to_vec();
            n.extend_from_slice(tagged.as_bytes());
            n.extend_from_slice(&l[end..]);
            l = n;
        }
        if seen_enc && l.starts_with(b"/UniqueID") {
            continue;
        }
        if l.starts_with(b"/Encoding") {
            seen_enc = true;
            if find(&l, b"array").is_some() {
                in_enc = true;
                out.push(l);
                continue;
            }
        }
        if in_enc {
            if l.starts_with(b"dup ") {
                continue;
            }
            if find(&l, b"readonly def").is_some() || l.starts_with(b"def") {
                for g in glyphs {
                    if let Some(c) = first_code(g) {
                        out.push(format!("dup {c} /{g} put").into_bytes());
                    }
                }
                out.push(l);
                in_enc = false;
                continue;
            }
            if l.starts_with(b"0 1 255") {
                l = b"0 1 255 {1 index exch /.notdef put} for".to_vec();
            }
        }
        out.push(l);
    }
    let mut r = out.join(&b'\n');
    r.push(b'\n');
    r
}

/// The highest subroutine number: PostScript arrays have at most 65535
/// elements. Higher numbers are those of a damaged font.
const MAX_SUBR: usize = 65534;

/// The highest `/lenIV` taken as valid (fonts have 4 or less).
const MAX_LEN_IV: i32 = 255;

/// An item of the private dictionary: a text line, or a line with binary
/// data (`<pre><n> RD <data><post>`).
struct PrivItem<'a> {
    pre: &'a [u8],
    bin: Option<(&'a [u8], &'a [u8], &'a [u8])>,
}

/// The first `<digits> RD ` or `<digits> -| ` in `line`: the start of the
/// digits, their value, the token and the end of the match.
fn find_rd(line: &[u8]) -> Option<(usize, usize, &[u8], usize)> {
    let mut p = 0;
    while p < line.len() {
        if !line[p].is_ascii_digit() {
            p += 1;
            continue;
        }
        let q = line[p..]
            .iter()
            .position(|c| !c.is_ascii_digit())
            .map_or(line.len(), |e| e + p);
        let rest = &line[q..];
        if rest.starts_with(b" RD ") || rest.starts_with(b" -| ") {
            let n = std::str::from_utf8(&line[p..q]).ok()?.parse().ok()?;
            return Some((p, n, &line[q + 1..q + 3], q + 4));
        }
        p = q;
    }
    None
}

fn line_end(b: &[u8], from: usize) -> usize {
    b[from.min(b.len())..]
        .iter()
        .position(|&c| c == b'\n' || c == b'\r')
        .map_or(b.len(), |e| e + from)
}

/// The private dictionary as items. `None` if binary data runs past the
/// end.
fn private_items(priv_: &[u8]) -> Option<Vec<PrivItem<'_>>> {
    let mut items = Vec::new();
    let mut i = 0;
    while i < priv_.len() {
        let eol = line_end(priv_, i);
        if let Some((p, n, rd, end)) = find_rd(&priv_[i..eol]) {
            let start = i + end;
            let data = priv_.get(start..start.checked_add(n)?)?;
            let j = start + n;
            let e2 = line_end(priv_, j);
            items.push(PrivItem {
                pre: &priv_[i..i + p],
                bin: Some((rd, data, &priv_[j..e2])),
            });
            i = e2;
        } else {
            items.push(PrivItem {
                pre: &priv_[i..eol],
                bin: None,
            });
            i = eol;
        }
        if priv_[i..].starts_with(b"\r\n") {
            i += 2;
        } else if i < priv_.len() {
            i += 1;
        }
    }
    Some(items)
}

/// `dup <n> ` (a subroutine entry's prefix): `n`.
fn subr_prefix(pre: &[u8]) -> Option<usize> {
    let s = std::str::from_utf8(pre).ok()?.trim_start();
    let s = s.strip_prefix("dup ")?.strip_suffix(' ')?;
    if s.is_empty() || !s.bytes().all(|c| c.is_ascii_digit()) {
        return None;
    }
    s.parse().ok()
}

/// `/<name> ` (a charstring entry's prefix): `name`.
fn glyph_prefix(pre: &[u8]) -> Option<&str> {
    let s = std::str::from_utf8(pre).ok()?.trim_start();
    let s = s.strip_prefix('/')?.strip_suffix(' ')?;
    (!s.is_empty() && !s.contains(char::is_whitespace)).then_some(s)
}

/// Decrypts a charstring with `len_iv` leading bytes (none and no
/// encryption if negative).
fn charstring_plain(data: &[u8], len_iv: i32) -> Vec<u8> {
    if len_iv < 0 {
        data.to_vec()
    } else {
        charstring_decrypt(data, len_iv as usize)
    }
}

/// Reads a charstring number at `cs[i]`: its value and length.
fn cs_number(cs: &[u8], i: usize) -> Option<(i32, usize)> {
    let v = *cs.get(i)?;
    Some(match v {
        32..=246 => (i32::from(v) - 139, 1),
        247..=250 => (
            (i32::from(v) - 247) * 256 + i32::from(*cs.get(i + 1)?) + 108,
            2,
        ),
        251..=254 => (
            -(i32::from(v) - 251) * 256 - i32::from(*cs.get(i + 1)?) - 108,
            2,
        ),
        255 => {
            let b = cs.get(i + 1..i + 5)?;
            (i32::from_be_bytes([b[0], b[1], b[2], b[3]]), 5)
        }
        _ => return None,
    })
}

/// The subroutines a decrypted charstring uses: `<n> callsubr`, the
/// replacement hints of `<n> 4 callsubr`, and `<n> 1 3 callothersubr`.
fn called_subrs(cs: &[u8]) -> Vec<usize> {
    let mut out = Vec::new();
    let mut st: Vec<i32> = Vec::new();
    let mut i = 0;
    while i < cs.len() {
        let v = cs[i];
        if v >= 32 {
            let Some((n, len)) = cs_number(cs, i) else {
                break;
            };
            st.push(n);
            i += len;
        } else if v == 10 {
            if let Some(&n) = st.last()
                && n >= 0
            {
                out.push(n as usize);
                if n == 4 && st.len() >= 2 && st[st.len() - 2] >= 0 {
                    out.push(st[st.len() - 2] as usize);
                }
            }
            st.clear();
            i += 1;
        } else if v == 12 {
            let Some(&op) = cs.get(i + 1) else { break };
            if op == 16 && st.len() >= 3 && st[st.len() - 1] == 3 && st[st.len() - 3] >= 0 {
                out.push(st[st.len() - 3] as usize);
            }
            if op != 16 && op != 17 {
                st.clear();
            }
            i += 2;
        } else {
            st.clear();
            i += 1;
        }
    }
    out
}

/// The private dictionary (decrypted, without its four leading bytes) of
/// a subset keeping glyphs `keep`.
fn subset_private(priv_: &[u8], keep: &BTreeSet<String>) -> Option<Vec<u8>> {
    let items = private_items(priv_)?;
    let len_iv = {
        let t = String::from_utf8_lossy(priv_);
        token_after(&t, "/lenIV")
            .and_then(|v| v.split_whitespace().next()?.parse::<i32>().ok())
            .unwrap_or(4)
    };
    if len_iv > MAX_LEN_IV {
        return None;
    }
    let mut subrs: HashMap<usize, &[u8]> = HashMap::new();
    let mut todo: Vec<usize> = vec![0, 1, 2, 3];
    let mut kept = 0;
    for it in &items {
        let Some((_, data, post)) = it.bin else {
            continue;
        };
        if let Some(k) = subr_prefix(it.pre)
            && matches!(post.trim_ascii(), b"NP" | b"|" | b"noaccess put")
        {
            subrs.insert(k, data);
        }
        if let Some(g) = glyph_prefix(it.pre)
            && keep.contains(g)
        {
            kept += 1;
            todo.extend(called_subrs(&charstring_plain(data, len_iv)));
        }
    }
    let mut used: BTreeSet<usize> = BTreeSet::new();
    while let Some(k) = todo.pop() {
        if used.contains(&k) {
            continue;
        }
        let Some(data) = subrs.get(&k) else { continue };
        used.insert(k);
        todo.extend(called_subrs(&charstring_plain(data, len_iv)));
    }
    let nsub = used.last().map_or(0, |&m| m + 1);
    let ret = if len_iv >= 0 {
        charstring_encrypt(&[11], len_iv as usize)
    } else {
        vec![11]
    };
    let mut out: Vec<Vec<u8>> = Vec::new();
    let mut in_subrs = false;
    for it in &items {
        let Some((rd, data, post)) = it.bin else {
            let mut l = norm_line(it.pre);
            if l.is_empty() || l.starts_with(b"/UniqueID") {
                continue;
            }
            if let Some(rest) = l.strip_prefix(b"/Subrs ")
                && let Some(sp) = rest.iter().position(|&c| c == b' ')
                && sp > 0
                && rest[..sp].iter().all(u8::is_ascii_digit)
                && rest[sp..].starts_with(b" array")
            {
                l = format!("/Subrs {nsub} array").into_bytes();
                in_subrs = true;
            } else if let Some(at) = find(&l, b"/CharStrings ") {
                let num = at + 13;
                let digits = l[num..].iter().take_while(|c| c.is_ascii_digit()).count();
                if digits > 0 && l[num + digits..].starts_with(b" dict dup begin") {
                    let mut n = l[..num].to_vec();
                    n.extend_from_slice(kept.to_string().as_bytes());
                    n.extend_from_slice(&l[num + digits..]);
                    l = n;
                    in_subrs = false;
                }
            }
            out.push(l);
            continue;
        };
        if in_subrs && let Some(k) = subr_prefix(it.pre) {
            if k >= nsub {
                continue;
            }
            let mut l = format!("dup {k} ").into_bytes();
            if used.contains(&k) {
                l.extend_from_slice(format!("{} ", data.len()).as_bytes());
                l.extend_from_slice(rd);
                l.push(b' ');
                l.extend_from_slice(data);
                l.extend_from_slice(&norm_tail(post, data));
            } else {
                l.extend_from_slice(format!("{} ", ret.len()).as_bytes());
                l.extend_from_slice(rd);
                l.push(b' ');
                l.extend_from_slice(&ret);
                l.push(b' ');
                l.extend_from_slice(post.trim_ascii());
            }
            out.push(l);
            continue;
        }
        let mut l = if let Some(g) = glyph_prefix(it.pre) {
            if !keep.contains(g) {
                continue;
            }
            format!("/{g} ").into_bytes()
        } else {
            let mut p = norm_line(it.pre);
            if !p.is_empty() {
                p.push(b' ');
            }
            p
        };
        l.extend_from_slice(format!("{} ", data.len()).as_bytes());
        l.extend_from_slice(rd);
        l.push(b' ');
        l.extend_from_slice(data);
        l.extend_from_slice(&norm_tail(post, data));
        out.push(l);
    }
    let mut r = out.join(&b'\n');
    r.push(b'\n');
    Some(r)
}

impl Type1 {
    /// The decrypted charstrings by glyph name, and the `Subrs`, for
    /// drawing the glyphs.
    pub fn charstrings(&self) -> (HashMap<String, Vec<u8>>, Vec<Vec<u8>>) {
        let mut glyphs = HashMap::new();
        let mut subrs = Vec::new();
        let plain = eexec_decrypt(&self.encrypted);
        let priv_ = plain.get(4..).unwrap_or_default();
        let Some(items) = private_items(priv_) else {
            return (glyphs, subrs);
        };
        let len_iv = {
            let t = String::from_utf8_lossy(priv_);
            token_after(&t, "/lenIV")
                .and_then(|v| v.split_whitespace().next()?.parse::<i32>().ok())
                .unwrap_or(4)
        };
        for it in &items {
            let Some((_, data, _)) = it.bin else {
                continue;
            };
            if let Some(g) = glyph_prefix(it.pre) {
                glyphs.insert(g.to_owned(), charstring_plain(data, len_iv));
            } else if let Some(n) = std::str::from_utf8(it.pre)
                .ok()
                .and_then(|p| p.trim().strip_prefix("dup")?.trim().parse::<usize>().ok())
            {
                if n > MAX_SUBR {
                    continue;
                }
                if subrs.len() <= n {
                    subrs.resize(n + 1, Vec::new());
                }
                subrs[n] = charstring_plain(data, len_iv);
            }
        }
        (glyphs, subrs)
    }

    /// The glyphs `names` with the components of their accented (`seac`)
    /// glyphs.
    pub fn with_seac_components(&self, names: &BTreeSet<String>) -> BTreeSet<String> {
        let mut out = names.clone();
        let plain = eexec_decrypt(&self.encrypted);
        let priv_ = plain.get(4..).unwrap_or_default();
        let Some(items) = private_items(priv_) else {
            return out;
        };
        let len_iv = {
            let t = String::from_utf8_lossy(priv_);
            token_after(&t, "/lenIV")
                .and_then(|v| v.split_whitespace().next()?.parse::<i32>().ok())
                .unwrap_or(4)
        };
        for it in &items {
            if let (Some(g), Some((_, data, _))) = (glyph_prefix(it.pre), it.bin)
                && names.contains(g)
                && let Some((a, b)) = seac_components(&charstring_plain(data, len_iv))
            {
                for c in [a, b] {
                    if let Some(n) = standard_encoding(c) {
                        out.insert(n.to_owned());
                    }
                }
            }
        }
        out
    }

    /// The subset of the font with the glyphs `keep` (and `.notdef`),
    /// named `tagged` (`TAG+Name`), as LuaTeX writes it. Returns `None` if
    /// the private part cannot be parsed (the caller then embeds the whole
    /// font).
    pub fn subset(&self, keep: &BTreeSet<String>, tagged: &str) -> Option<Type1> {
        let plain = eexec_decrypt(&self.encrypted);
        let (lead, priv_) = plain.split_at_checked(4)?;
        let mut keep_all = keep.clone();
        keep_all.insert(".notdef".to_owned());
        let mut private = lead.to_vec();
        private.extend_from_slice(&subset_private(priv_, &keep_all)?);
        let mut sub = self.clone();
        sub.encrypted = eexec_encrypt(&private);
        sub.clear = subset_clear(&self.clear, tagged, keep);
        Some(sub)
    }
}

/// Encrypts a charstring (key 4330) with `len_iv` leading zero bytes.
fn charstring_encrypt(plain: &[u8], len_iv: usize) -> Vec<u8> {
    let mut r: u16 = 4330;
    std::iter::repeat_n(0u8, len_iv)
        .chain(plain.iter().copied())
        .map(|p| {
            let c = p ^ (r >> 8) as u8;
            r = (u16::from(c).wrapping_add(r))
                .wrapping_mul(52845)
                .wrapping_add(22719);
            c
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cmr10() {
        let Ok(out) = std::process::Command::new("kpsewhich")
            .arg("cmr10.pfb")
            .output()
        else {
            return;
        };
        let path = String::from_utf8_lossy(&out.stdout).trim().to_owned();
        let Ok(data) = std::fs::read(&path) else {
            return;
        };
        let f = Type1::parse(&data).unwrap();
        assert_eq!(f.font_name, "CMR10");
        assert_eq!(f.bbox, [-40, -250, 1009, 750]);
        assert_eq!(f.stem_v, 69);
        assert_eq!(f.builtin[72].as_deref(), Some("H"));
        let keep: BTreeSet<String> = ["H", "e", "l", "o"].iter().map(|s| s.to_string()).collect();
        let sub = f.subset(&keep, "ABCDEF+CMR10").unwrap();
        assert!(sub.encrypted.len() < f.encrypted.len());
        let text = String::from_utf8_lossy(&eexec_decrypt(&sub.encrypted)).into_owned();
        assert!(text.contains("/CharStrings 5 dict dup begin"));
        assert!(text.contains("/H ") && !text.contains("/W "));
        assert!(!text.contains("/UniqueID"));
        let clear = String::from_utf8_lossy(&sub.clear).into_owned();
        assert!(clear.contains("/FontName /ABCDEF+CMR10 def\n"));
        assert!(clear.contains(
            "0 1 255 {1 index exch /.notdef put} for\ndup 72 /H put\ndup 101 /e put\n\
             dup 108 /l put\ndup 111 /o put\nreadonly def\n"
        ));
    }

    #[test]
    fn encoding_entries() {
        assert_eq!(encoding_entry("0/degree put"), Some((0, "degree")));
        assert_eq!(encoding_entry("72 /H put\n"), Some((72, "H")));
        assert_eq!(encoding_entry("x /H put"), None);
        assert_eq!(encoding_entry("7 /H def"), None);
    }

    #[test]
    fn subset_charstring_past_the_end() {
        // Fuzzing: a charstring length beyond the end of the data.
        let plain = b"0000/CharStrings 1 dict dup begin\n/a 99999 RD xy ND\nend\n";
        let f = Type1 {
            clear: Vec::new(),
            encrypted: eexec_encrypt(plain),
            font_name: String::new(),
            bbox: [0; 4],
            italic_angle: 0.0,
            stem_v: 0,
            builtin: Vec::new(),
        };
        assert!(f.subset(&BTreeSet::new(), "X").is_none());
    }

    /// A font with the private dictionary `plain` (after four random bytes).
    fn with_private(plain: &[u8]) -> Type1 {
        Type1::from_parts(b"/FontName /X def\n".to_vec(), eexec_encrypt(plain)).unwrap()
    }

    #[test]
    fn subroutine_numbers_out_of_range() {
        for n in ["18446744073709551615", "9999999999999"] {
            let plain = format!("0000/Subrs 1 array\ndup {n} 5 RD 00000 NP\n/a 5 RD 00000 ND\n");
            let (glyphs, subrs) = with_private(plain.as_bytes()).charstrings();
            assert_eq!((glyphs.len(), subrs.len()), (1, 0));
        }
    }

    #[test]
    fn len_iv_out_of_range() {
        let plain = b"0000/lenIV 2000000000 def\n/Subrs 6 array\ndup 3 5 RD 00000 NP\n\
            /CharStrings 1 dict dup begin\n/a 5 RD 00000 ND\nend\n";
        assert!(with_private(plain).subset(&BTreeSet::new(), "X").is_none());
    }

    #[test]
    fn eexec_round_trip() {
        let data = b"some private dictionary text".to_vec();
        assert_eq!(eexec_decrypt(&eexec_encrypt(&data)), data);
    }
}
