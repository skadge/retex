//! Type 1 fonts for TFM-based TeX fonts: the font map (`pdftex.map`),
//! encoding files (`.enc`), Type 1 programs (`.pfb`/`.pfa`) and the PDF
//! font objects.
//!
//! A TeX font loaded from a TFM file is drawn with the Type 1 font its map
//! line names: `tfmname PSName "effects" <enc.enc <font.pfb`. The PDF font
//! is a simple font (one byte per character) whose `/Widths` come from the
//! TFM metrics.

use std::collections::{BTreeSet, HashMap};

/// One line of the font map.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MapEntry {
    /// The TFM name.
    pub tfm: String,
    /// The PostScript name.
    pub ps_name: String,
    /// The encoding file, for `ReEncodeFont`.
    pub encoding: Option<String>,
    /// The font file to embed.
    pub font_file: Option<String>,
    /// `SlantFont` value.
    pub slant: Option<f64>,
    /// `ExtendFont` value.
    pub extend: Option<f64>,
}

/// A font map, indexed by TFM name on first use.
#[derive(Debug, Default)]
pub struct FontMap {
    lines: HashMap<String, String>,
}

impl FontMap {
    /// Indexes the lines of a map file (the first entry of a name wins).
    pub fn parse(text: &str) -> FontMap {
        let mut lines = HashMap::new();
        for l in text.lines() {
            let l = l.trim_start();
            if l.is_empty() || matches!(l.as_bytes()[0], b'%' | b'#' | b';' | b'*') {
                continue;
            }
            if let Some(name) = l.split_whitespace().next() {
                lines.entry(name.to_owned()).or_insert_with(|| l.to_owned());
            }
        }
        FontMap { lines }
    }

    /// The entry for TFM font `tfm`.
    pub fn get(&self, tfm: &str) -> Option<MapEntry> {
        parse_map_line(self.lines.get(tfm)?)
    }
}

/// Parses one map line.
pub fn parse_map_line(line: &str) -> Option<MapEntry> {
    let mut e = MapEntry::default();
    let mut rest = line.trim();
    let mut words = 0;
    while !rest.is_empty() {
        if let Some(r) = rest.strip_prefix('"') {
            let end = r.find('"').unwrap_or(r.len());
            let effects: Vec<&str> = r[..end].split_whitespace().collect();
            for w in effects.windows(2) {
                match w[1] {
                    "SlantFont" => e.slant = w[0].parse().ok(),
                    "ExtendFont" => e.extend = w[0].parse().ok(),
                    _ => {}
                }
            }
            rest = r.get(end + 1..).unwrap_or("").trim_start();
            continue;
        }
        let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
        let word = &rest[..end];
        rest = rest[end..].trim_start();
        if let Some(f) = word.strip_prefix('<') {
            let f = f.trim_start_matches(['<', '[']);
            let f = if f.is_empty() {
                // `< file` with a space.
                let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
                let f = &rest[..end];
                rest = rest[end..].trim_start();
                f
            } else {
                f
            };
            if f.ends_with(".enc") {
                e.encoding = Some(f.to_owned());
            } else {
                e.font_file = Some(f.to_owned());
            }
        } else {
            match words {
                0 => e.tfm = word.to_owned(),
                1 => e.ps_name = word.to_owned(),
                _ => {}
            }
            words += 1;
        }
    }
    if e.ps_name.is_empty() {
        e.ps_name = e.tfm.clone();
    }
    (!e.tfm.is_empty()).then_some(e)
}

/// Parses an encoding file: the 256 glyph names of its vector.
pub fn parse_encoding(text: &str) -> Vec<String> {
    let mut names = Vec::with_capacity(256);
    // Drop comments, then take the names between [ and ].
    let body: String = text
        .lines()
        .map(|l| l.split('%').next().unwrap_or(""))
        .collect::<Vec<_>>()
        .join(" ");
    let vector = body
        .find('[')
        .and_then(|a| Some((a, body[a..].rfind(']')? + a)));
    if let Some((a, b)) = vector {
        for t in body[a + 1..b].split_whitespace() {
            if let Some(n) = t.strip_prefix('/') {
                names.push(n.to_owned());
            }
        }
    }
    names.resize(256, ".notdef".to_owned());
    names
}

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

/// A six-letter subset tag derived from the glyph names kept.
pub fn subset_tag(names: &BTreeSet<String>, ps_name: &str) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in names
        .iter()
        .flat_map(|n| n.bytes().chain([0]))
        .chain(ps_name.bytes())
    {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    (0..6)
        .map(|i| (b'A' + ((h >> (i * 5)) % 26) as u8) as char)
        .collect()
}

/// A Type 1 font for the TeX fonts loaded from one TFM file, from its map
/// line.
#[derive(Clone, Debug, Default)]
pub struct Type1Spec {
    /// The TFM name.
    pub tfm: String,
    /// The PostScript name.
    pub ps_name: String,
    /// The font file named by the map line (`cmr10.pfb`), if any.
    pub font_file: Option<String>,
    /// The parsed font file.
    pub program: Option<std::sync::Arc<Type1>>,
    /// The encoding file named by the map line (`lm-ec.enc`), if any.
    pub enc_file: Option<String>,
    /// Its glyph names.
    pub encoding: Option<Vec<String>>,
    /// Metrics from the TFM file.
    pub metrics: SimpleMetrics,
    /// `SlantFont` and `ExtendFont` of the map line, in thousandths.
    pub slant: i64,
    /// See `slant`.
    pub extend: i64,
    /// Entries added to the font dictionary (`\pdfextension fontattr`,
    /// `pdf.setfontattributes`).
    pub attrs: Vec<u8>,
    /// The PK rasters of a font without a Type 1 font, drawn as a Type 3
    /// font (see [`crate::pk`]).
    pub bitmap: Option<crate::pk::Bitmap>,
}

/// Metrics the PDF font needs from the TeX side.
#[derive(Clone, Debug, Default)]
pub struct SimpleMetrics {
    /// Advance widths in tenths of a thousandth of an em, by character code.
    pub widths: HashMap<u8, i32>,
    /// Ascent, descent, cap height and x-height in thousandths of an em.
    pub ascent: i32,
    /// Descent (negative).
    pub descent: i32,
    /// Cap height.
    pub cap_height: i32,
    /// X-height.
    pub x_height: i32,
}

/// The `/Widths` array of a font using characters `used` (written as a
/// separate object): from the first to the last character used, 0 for the
/// others.
pub fn widths_array(used: &BTreeSet<u8>, metrics: &SimpleMetrics) -> Vec<u8> {
    let first = used.first().copied().unwrap_or(0);
    let last = used.last().copied().unwrap_or(0);
    let mut d = String::from("[");
    for c in first..=last {
        let w = if used.contains(&c) {
            metrics.widths.get(&c).copied().unwrap_or(0)
        } else {
            0
        };
        // Tenths of a unit, written with one decimal when needed.
        if w % 10 == 0 {
            d.push_str(&format!("{} ", w / 10));
        } else {
            let sign = if w < 0 { "-" } else { "" };
            d.push_str(&format!("{sign}{}.{} ", (w / 10).abs(), (w % 10).abs()));
        }
    }
    d.push(']');
    d.into_bytes()
}

/// Objects a Type 1 font dictionary refers to.
#[derive(Clone, Copy, Debug)]
pub struct FontDictRefs {
    /// `/FontDescriptor` (none for a font that is not embedded).
    pub descriptor: Option<crate::ObjRef>,
    /// `/Widths`.
    pub widths: crate::ObjRef,
    /// `/Encoding` (none for the font's built-in encoding).
    pub encoding: Option<crate::ObjRef>,
    /// `/ToUnicode` (`\pdfvariable gentounicode`).
    pub to_unicode: Option<crate::ObjRef>,
}

/// The font dictionary of a Type 1 font named `base_font` using
/// characters `used`.
pub fn font_dict(
    base_font: &str,
    used: &BTreeSet<u8>,
    refs: FontDictRefs,
    attrs: &[u8],
) -> Vec<u8> {
    let first = used.first().copied().unwrap_or(0);
    let last = used.last().copied().unwrap_or(0);
    let mut d = format!("<< /Type /Font /Subtype /Type1 /BaseFont /{base_font}");
    if let Some(r) = refs.descriptor {
        d.push_str(&format!(" /FontDescriptor {r}"));
    }
    d.push_str(&format!(
        " /FirstChar {first} /LastChar {last} /Widths {}",
        refs.widths
    ));
    if let Some(r) = refs.encoding {
        d.push_str(&format!(" /Encoding {r}"));
    }
    if let Some(r) = refs.to_unicode {
        d.push_str(&format!(" /ToUnicode {r}"));
    }
    if !attrs.is_empty() {
        d.push(' ');
        d.push_str(&String::from_utf8_lossy(attrs));
    }
    d.push_str(" >>");
    d.into_bytes()
}

/// The encoding dictionary for the characters `used` (by all fonts using
/// encoding `enc`): `/Differences` with runs of consecutive codes.
pub fn encoding_dict(used: &BTreeSet<u8>, enc: &[String]) -> Vec<u8> {
    let mut d = String::from("<< /Type /Encoding /Differences [ ");
    let mut next: Option<u8> = None;
    for &c in used {
        if next != Some(c) {
            d.push_str(&format!("{c} "));
        }
        d.push('/');
        d.push_str(enc.get(usize::from(c)).map_or(".notdef", String::as_str));
        d.push(' ');
        next = c.checked_add(1);
    }
    d.push_str("] >>");
    d.into_bytes()
}

/// The font descriptor's body. `charset` lists the glyphs of the subset
/// (`/CharSet`, unless omitted).
pub fn descriptor(
    font: &Type1,
    font_name: &str,
    metrics: &SimpleMetrics,
    charset: Option<&BTreeSet<String>>,
    file: crate::ObjRef,
) -> Vec<u8> {
    let [a, b, c, d] = font.bbox;
    let mut s = format!(
        "<< /Type /FontDescriptor /FontName /{font_name} /Flags 4 /FontBBox [ {a} {b} {c} {d} ] \
         /Ascent {} /CapHeight {} /Descent {} /ItalicAngle {} /StemV {} /XHeight {}",
        metrics.ascent,
        metrics.cap_height,
        metrics.descent,
        font.italic_angle.trunc() as i64,
        font.stem_v,
        metrics.x_height
    );
    if let Some(names) = charset {
        s.push_str(" /CharSet(");
        for n in names {
            s.push_str(" /");
            s.push_str(n);
        }
        s.push(')');
    }
    s.push_str(&format!(" /FontFile {file} >>"));
    s.into_bytes()
}

/// The Unicode text of glyph `name`, as UTF-16 code units: from
/// `\pdfextension glyphtounicode` (`table`), else from a `uniXXXX` or
/// `uXXXX` name; a suffix after a dot is ignored and the parts of a name
/// with underscores (`f_f_i`) are concatenated.
pub fn glyph_unicode(name: &str, table: &HashMap<String, Vec<u16>>) -> Option<Vec<u16>> {
    if let Some(v) = table.get(name) {
        return Some(v.clone());
    }
    let base = name.split('.').next().unwrap_or(name);
    if base.is_empty() {
        return None;
    }
    if base != name
        && let Some(v) = table.get(base)
    {
        return Some(v.clone());
    }
    if base.contains('_') {
        let mut out = Vec::new();
        for part in base.split('_') {
            out.extend(glyph_unicode(part, table)?);
        }
        return Some(out);
    }
    let hex = |h: &str| {
        h.bytes()
            .all(|c| c.is_ascii_digit() || (b'A'..=b'F').contains(&c))
    };
    let cps: Vec<u32> = if let Some(h) = base.strip_prefix("uni")
        && !h.is_empty()
        && h.len() % 4 == 0
        && hex(h)
    {
        (0..h.len() / 4)
            .map(|i| u32::from_str_radix(&h[i * 4..i * 4 + 4], 16).unwrap_or(0))
            .collect()
    } else if let Some(h) = base.strip_prefix('u')
        && (4..=6).contains(&h.len())
        && hex(h)
    {
        vec![u32::from_str_radix(h, 16).ok()?]
    } else {
        return None;
    };
    let mut units = Vec::new();
    for cp in cps {
        let ch = char::from_u32(cp)?;
        let mut buf = [0u16; 2];
        units.extend_from_slice(ch.encode_utf16(&mut buf));
    }
    Some(units)
}

/// Parses the Unicode side of `\pdfextension glyphtounicode`: hex numbers
/// separated by spaces, each a UTF-16 code unit as written (observed:
/// `D875 DFCB` is written as is), or a code point above U+FFFF.
pub fn parse_unicode_value(text: &str) -> Option<Vec<u16>> {
    let mut v = Vec::new();
    for t in text.split_whitespace() {
        let n = u32::from_str_radix(t, 16).ok()?;
        match u16::try_from(n) {
            Ok(u) => v.push(u),
            Err(_) => {
                let mut buf = [0u16; 2];
                v.extend_from_slice(char::from_u32(n)?.encode_utf16(&mut buf));
            }
        }
    }
    (!v.is_empty()).then_some(v)
}

/// The `ToUnicode` CMap of a Type 1 font whose encoding is `label`
/// (`<enc>` for an encoding file, `<tfm>-builtin` for the built-in one)
/// and maps codes to `names`. Every code with a known Unicode value is
/// mapped, used or not: consecutive codes with consecutive values in
/// `bfrange`s, the others in `bfchar`s, at most 100 per block.
pub fn type1_cmap(
    label: &str,
    names: &[Option<String>],
    table: &HashMap<String, Vec<u16>>,
) -> Vec<u8> {
    let map: Vec<Option<Vec<u16>>> = (0..256)
        .map(|c| {
            names
                .get(c)
                .and_then(Option::as_deref)
                .filter(|n| *n != ".notdef")
                .and_then(|n| glyph_unicode(n, table))
        })
        .collect();
    let mut ranges: Vec<(usize, usize, u16)> = Vec::new();
    let mut chars: Vec<(usize, &[u16])> = Vec::new();
    let mut c = 0;
    while c < 256 {
        let Some(v) = &map[c] else {
            c += 1;
            continue;
        };
        let (s, mut e) = (c, c);
        if let [u] = v[..] {
            // Observed: a range [s, e] also ends where it is longer than
            // what is left after it (e - s + 1 > 255 - e).
            while e + 1 < 256
                && e - s < 255 - e
                && let Some([n]) = map[e + 1].as_deref()
                && u32::from(*n) == u32::from(u) + (e + 1 - s) as u32
                && *n >> 8 == u >> 8
            {
                e += 1;
            }
        }
        if e > s {
            ranges.push((s, e, v[0]));
        } else {
            chars.push((s, v));
        }
        c = e + 1;
    }
    let mut out = format!(
        "%!PS-Adobe-3.0 Resource-CMap\n\
         %%DocumentNeededResources: ProcSet (CIDInit)\n\
         %%IncludeResource: ProcSet (CIDInit)\n\
         %%BeginResource: CMap (TeX-{label}-0)\n\
         %%Title: (TeX-{label}-0 TeX {label} 0)\n\
         %%Version: 1.000\n\
         %%EndComments\n\
         /CIDInit /ProcSet findresource begin\n\
         12 dict begin\n\
         begincmap\n\
         /CIDSystemInfo\n\
         << /Registry (TeX)\n\
         /Ordering ({label})\n\
         /Supplement 0\n\
         >> def\n\
         /CMapName /TeX-{label}-0 def\n\
         /CMapType 2 def\n\
         1 begincodespacerange\n\
         <00> <FF>\n\
         endcodespacerange\n"
    );
    for chunk in ranges.chunks(100) {
        out.push_str(&format!("{} beginbfrange\n", chunk.len()));
        for (s, e, u) in chunk {
            out.push_str(&format!("<{s:02X}> <{e:02X}> <{u:04X}>\n"));
        }
        out.push_str("endbfrange\n");
    }
    for chunk in chars.chunks(100) {
        out.push_str(&format!("{} beginbfchar\n", chunk.len()));
        for (c, v) in chunk {
            out.push_str(&format!("<{c:02X}> <"));
            for u in *v {
                out.push_str(&format!("{u:04X}"));
            }
            out.push_str(">\n");
        }
        out.push_str("endbfchar\n");
    }
    out.push_str(
        "endcmap\n\
         CMapName currentdict /CMap defineresource pop\n\
         end\n\
         end\n\
         %%EndResource\n\
         %%EOF\n",
    );
    out.into_bytes()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn map_lines() {
        let e = parse_map_line(
            "ec-lmr10 LMRoman10-Regular \" enclmec ReEncodeFont \" <lm-ec.enc <lmr10.pfb",
        )
        .unwrap();
        assert_eq!(e.ps_name, "LMRoman10-Regular");
        assert_eq!(e.encoding.as_deref(), Some("lm-ec.enc"));
        assert_eq!(e.font_file.as_deref(), Some("lmr10.pfb"));
        let s = parse_map_line("pplro8r URWPalladioL-Roma \" .167 SlantFont TeXBase1Encoding ReEncodeFont \" <8r.enc <uplr8a.pfb").unwrap();
        assert_eq!(s.slant, Some(0.167));
        let base = parse_map_line("cmr10 CMR10 <cmr10.pfb").unwrap();
        assert_eq!(
            (base.encoding, base.font_file.as_deref()),
            (None, Some("cmr10.pfb"))
        );
        let ne = parse_map_line("ptmr8r NimbusRomNo9L-Regu").unwrap();
        assert_eq!(ne.font_file, None);
    }

    #[test]
    fn encodings() {
        let e = parse_encoding("% comment\n/X [ /a /b % c\n /c ] def\n");
        assert_eq!(&e[..3], &["a", "b", "c"]);
        assert_eq!(e.len(), 256);
        // A ] before the [ (found by fuzzing).
        let e = parse_encoding("] /X [ /a");
        assert_eq!(e[0], ".notdef");
    }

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

    #[test]
    fn eexec_round_trip() {
        let data = b"some private dictionary text".to_vec();
        assert_eq!(eexec_decrypt(&eexec_encrypt(&data)), data);
    }
}
