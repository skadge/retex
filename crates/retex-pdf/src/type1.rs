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
    if let (Some(a), Some(b)) = (body.find('['), body.rfind(']')) {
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
                let mut it = rest.split_whitespace();
                if let (Some(code), Some(name), Some(put)) = (it.next(), it.next(), it.next())
                    && put == "put"
                    && let (Ok(c), Some(n)) = (code.parse::<usize>(), name.strip_prefix('/'))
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
    }
}
