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
        if !text.contains("/Encoding StandardEncoding") {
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

impl Type1 {
    /// A copy of the font with only the glyphs named in `keep` (plus
    /// `.notdef` and the components of accented `seac` glyphs) in its
    /// `/CharStrings`. All `/Subrs` are kept. Returns `None` if the private
    /// part cannot be parsed (the caller then embeds the whole font).
    pub fn subset(&self, keep: &BTreeSet<String>) -> Option<Type1> {
        let plain = eexec_decrypt(&self.encrypted);
        let len_iv = {
            let t = String::from_utf8_lossy(&plain);
            token_after(&t, "/lenIV")
                .and_then(|v| v.split_whitespace().next()?.parse::<usize>().ok())
                .unwrap_or(4)
        };
        let cs_at = find(&plain, b"/CharStrings")?;
        // "/CharStrings <n> dict dup begin" then the entries.
        let after = &plain[cs_at..];
        let begin = find(after, b"begin")? + 5;
        let head = &plain[..cs_at];
        let mut pos = cs_at + begin;
        let mut entries: Vec<(String, Vec<u8>)> = Vec::new();
        loop {
            while pos < plain.len() && plain[pos].is_ascii_whitespace() {
                pos += 1;
            }
            if plain.get(pos) != Some(&b'/') {
                break;
            }
            let start = pos;
            let name_end = plain[pos..].iter().position(|c| c.is_ascii_whitespace())? + pos;
            let name = String::from_utf8_lossy(&plain[pos + 1..name_end]).into_owned();
            pos = name_end + 1;
            let num_end = plain[pos..].iter().position(|c| c.is_ascii_whitespace())? + pos;
            let len: usize = std::str::from_utf8(&plain[pos..num_end])
                .ok()?
                .parse()
                .ok()?;
            pos = num_end + 1;
            // The RD token, one space, then the binary data.
            let rd_end = plain[pos..].iter().position(|&c| c == b' ')? + pos;
            pos = (rd_end + 1).checked_add(len)?;
            // The ND token up to the end of the line.
            let line_end = plain
                .get(pos..)?
                .iter()
                .position(|&c| c == b'\n' || c == b'\r')
                .map_or(plain.len(), |e| e + pos);
            pos = line_end;
            entries.push((name, plain[start..pos].to_vec()));
        }
        let tail = &plain[pos..];
        let decrypt_entry = |raw: &[u8], skip: usize| -> Option<Vec<u8>> {
            // `<skip bytes> <len> RD <data> …`
            let rest = &raw[skip..];
            let sp = rest.iter().position(|&c| c == b' ')?;
            let len: usize = std::str::from_utf8(&rest[..sp]).ok()?.parse().ok()?;
            let data_at = skip + sp + 1;
            let rd = raw[data_at..].iter().position(|&c| c == b' ')? + data_at + 1;
            Some(charstring_decrypt(raw.get(rd..rd + len)?, len_iv))
        };
        // Glyphs to keep, with seac components.
        let mut wanted: BTreeSet<String> = keep.clone();
        wanted.insert(".notdef".to_owned());
        for (name, raw) in &entries {
            if !keep.contains(name) {
                continue;
            }
            let name_len = name.len() + 2;
            let rest = &raw[name_len..];
            let sp = rest.iter().position(|&c| c == b' ')?;
            let len: usize = std::str::from_utf8(&rest[..sp]).ok()?.parse().ok()?;
            let data_at = name_len + sp + 1;
            let rd = raw[data_at..].iter().position(|&c| c == b' ')? + data_at + 1;
            let cs = charstring_decrypt(raw.get(rd..rd + len)?, len_iv);
            if let Some((a, b)) = seac_components(&cs) {
                for c in [a, b] {
                    if let Some(n) = standard_encoding(c) {
                        wanted.insert(n.to_owned());
                    }
                }
            }
        }
        let kept: Vec<&(String, Vec<u8>)> =
            entries.iter().filter(|(n, _)| wanted.contains(n)).collect();
        // Subroutines reached from the kept glyphs (0–3 are reserved for
        // flex and hint replacement); the others become a bare `return`.
        let head = prune_subrs(
            head,
            len_iv,
            kept.iter()
                .filter_map(|(n, raw)| decrypt_entry(raw, n.len() + 2)),
        )
        .unwrap_or_else(|| head.to_vec());
        let mut out = head;
        out.extend_from_slice(format!("/CharStrings {} dict dup begin", kept.len()).as_bytes());
        for (_, raw) in kept {
            out.push(b'\n');
            out.extend_from_slice(raw);
        }
        out.extend_from_slice(tail);
        let mut sub = self.clone();
        sub.encrypted = eexec_encrypt(&out);
        sub.clear = prune_encoding(&self.clear, &wanted);
        Some(sub)
    }
}

/// Drops the built-in encoding entries (`dup <code> /<name> put`) of
/// glyphs that are not kept.
fn prune_encoding(clear: &[u8], keep: &BTreeSet<String>) -> Vec<u8> {
    let text = String::from_utf8_lossy(clear);
    if !text.contains("/Encoding") || text.contains("/Encoding StandardEncoding") {
        return clear.to_vec();
    }
    let mut out = String::with_capacity(text.len());
    for line in text.split_inclusive('\n') {
        let mut it = line.split_whitespace();
        let drop = matches!(
            (it.next(), it.next(), it.next(), it.next()),
            (Some("dup"), Some(code), Some(name), Some("put"))
                if code.parse::<u32>().is_ok()
                    && name.strip_prefix('/').is_some_and(|n| !keep.contains(n))
        );
        if !drop {
            out.push_str(line);
        }
    }
    out.into_bytes()
}

/// The subroutine numbers called (op 10) in a decrypted charstring.
fn called_subrs(cs: &[u8]) -> Vec<usize> {
    let mut out = Vec::new();
    let mut last: Option<i32> = None;
    let mut i = 0;
    while i < cs.len() {
        let v = cs[i];
        match v {
            32..=246 => {
                last = Some(i32::from(v) - 139);
                i += 1;
            }
            247..=250 => {
                last = cs
                    .get(i + 1)
                    .map(|&b| (i32::from(v) - 247) * 256 + i32::from(b) + 108);
                i += 2;
            }
            251..=254 => {
                last = cs
                    .get(i + 1)
                    .map(|&b| -(i32::from(v) - 251) * 256 - i32::from(b) - 108);
                i += 2;
            }
            255 => {
                last = cs
                    .get(i + 1..i + 5)
                    .map(|b| i32::from_be_bytes([b[0], b[1], b[2], b[3]]));
                i += 5;
            }
            10 => {
                if let Some(n) = last.filter(|&n| n >= 0) {
                    out.push(n as usize);
                }
                last = None;
                i += 1;
            }
            12 => {
                last = None;
                i += 2;
            }
            _ => {
                last = None;
                i += 1;
            }
        }
    }
    out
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

/// Replaces the subroutines not reached from `glyphs` (decrypted kept
/// charstrings) by `return` in the part of the private dictionary before
/// `/CharStrings`. Returns `None` if the `/Subrs` array cannot be parsed.
fn prune_subrs(
    head: &[u8],
    len_iv: usize,
    glyphs: impl Iterator<Item = Vec<u8>>,
) -> Option<Vec<u8>> {
    let at = find(head, b"/Subrs")?;
    let arr = find(&head[at..], b"array")? + at + 5;
    // Entries: dup <i> <len> RD <data> NP
    let mut subrs: Vec<(usize, usize, usize, usize)> = Vec::new(); // (index, start, data start, end)
    let mut pos = arr;
    loop {
        while pos < head.len() && head[pos].is_ascii_whitespace() {
            pos += 1;
        }
        if !head[pos..].starts_with(b"dup ") {
            break;
        }
        let start = pos;
        pos += 4;
        let sp = head[pos..].iter().position(|&c| c == b' ')? + pos;
        let idx: usize = std::str::from_utf8(&head[pos..sp]).ok()?.parse().ok()?;
        pos = sp + 1;
        let sp = head[pos..].iter().position(|&c| c == b' ')? + pos;
        let len: usize = std::str::from_utf8(&head[pos..sp]).ok()?.parse().ok()?;
        pos = sp + 1;
        let rd = head[pos..].iter().position(|&c| c == b' ')? + pos + 1;
        let end = rd + len;
        pos = head[end..]
            .iter()
            .position(|&c| c == b'\n' || c == b'\r')
            .map_or(head.len(), |e| e + end);
        subrs.push((idx, start, rd, end));
        if pos >= head.len() {
            break;
        }
    }
    let data = |i: usize| -> Option<Vec<u8>> {
        let &(_, _, rd, end) = subrs.iter().find(|s| s.0 == i)?;
        Some(charstring_decrypt(&head[rd..end], len_iv))
    };
    let mut used: BTreeSet<usize> = (0..4).collect();
    let mut todo: Vec<usize> = glyphs.flat_map(|g| called_subrs(&g)).collect();
    while let Some(i) = todo.pop() {
        if used.insert(i)
            && let Some(cs) = data(i)
        {
            todo.extend(called_subrs(&cs));
        }
    }
    for i in 0..4 {
        if let Some(cs) = data(i) {
            todo.extend(called_subrs(&cs));
        }
    }
    while let Some(i) = todo.pop() {
        if used.insert(i)
            && let Some(cs) = data(i)
        {
            todo.extend(called_subrs(&cs));
        }
    }
    let ret = charstring_encrypt(&[11], len_iv);
    let mut out = head[..subrs.first().map_or(arr, |s| s.1)].to_vec();
    let mut last_end = subrs.first().map_or(arr, |s| s.1);
    for &(idx, start, rd, end) in &subrs {
        out.extend_from_slice(&head[last_end..start]);
        if used.contains(&idx) {
            out.extend_from_slice(&head[start..end]);
        } else {
            // "dup <i> <len> RD " + new data; the RD token is kept.
            let rd_token_start = head[start..rd - 1]
                .iter()
                .rposition(|&c| c == b' ')
                .map_or(rd - 1, |p| start + p + 1);
            out.extend_from_slice(format!("dup {idx} {} ", ret.len()).as_bytes());
            out.extend_from_slice(&head[rd_token_start..rd]);
            out.extend_from_slice(&ret);
        }
        last_end = end;
    }
    out.extend_from_slice(&head[last_end..]);
    Some(out)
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

/// Writes the font dictionary, descriptor and (if `program` is given)
/// the font file of a Type 1 font used for characters `used`. Returns the
/// font dictionary's body; the caller has allocated `descriptor` and
/// `file` object numbers.
pub fn font_dict(
    ps_name: &str,
    used: &BTreeSet<u8>,
    metrics: &SimpleMetrics,
    encoding: Option<&[String]>,
    descriptor: Option<crate::ObjRef>,
) -> Vec<u8> {
    let first = used.first().copied().unwrap_or(0);
    let last = used.last().copied().unwrap_or(0);
    let mut d = format!(
        "<< /Type /Font /Subtype /Type1 /BaseFont /{ps_name} /FirstChar {first} /LastChar {last} /Widths ["
    );
    for c in first..=last {
        let w = if used.contains(&c) {
            metrics.widths.get(&c).copied().unwrap_or(0)
        } else {
            0
        };
        // Tenths of a unit, written with one decimal when needed.
        if w % 10 == 0 {
            d.push_str(&format!(" {}", w / 10));
        } else {
            d.push_str(&format!(" {}.{}", w / 10, (w % 10).abs()));
        }
    }
    d.push_str(" ]");
    if let Some(r) = descriptor {
        d.push_str(&format!(" /FontDescriptor {r}"));
    }
    if let Some(enc) = encoding {
        d.push_str(" /Encoding << /Type /Encoding /Differences [ ");
        d.push_str(&first.to_string());
        for c in first..=last {
            d.push_str(" /");
            d.push_str(enc.get(usize::from(c)).map_or(".notdef", String::as_str));
        }
        d.push_str(" ] >>");
    }
    d.push_str(" >>");
    d.into_bytes()
}

/// The font descriptor's body.
pub fn descriptor(
    font: &Type1,
    ps_name: &str,
    metrics: &SimpleMetrics,
    file: crate::ObjRef,
) -> Vec<u8> {
    let [a, b, c, d] = font.bbox;
    let angle = if font.italic_angle.fract() == 0.0 {
        format!("{}", font.italic_angle as i64)
    } else {
        format!("{}", font.italic_angle)
    };
    format!(
        "<< /Type /FontDescriptor /FontName /{ps_name} /Flags 4 /FontBBox [ {a} {b} {c} {d} ] \
         /ItalicAngle {angle} /Ascent {} /Descent {} /CapHeight {} /XHeight {} /StemV {} \
         /FontFile {file} >>",
        metrics.ascent, metrics.descent, metrics.cap_height, metrics.x_height, font.stem_v
    )
    .into_bytes()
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
        let sub = f.subset(&keep).unwrap();
        assert!(sub.encrypted.len() < f.encrypted.len());
        let text = String::from_utf8_lossy(&eexec_decrypt(&sub.encrypted)).into_owned();
        assert!(text.contains("/CharStrings 5 dict dup begin"));
        assert!(text.contains("/H ") && !text.contains("/W "));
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
        assert!(f.subset(&BTreeSet::new()).is_none());
    }

    #[test]
    fn eexec_round_trip() {
        let data = b"some private dictionary text".to_vec();
        assert_eq!(eexec_decrypt(&eexec_encrypt(&data)), data);
    }
}
