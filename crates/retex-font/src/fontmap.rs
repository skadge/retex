//! The font map (`pdftex.map`) and encoding files (`.enc`), which give
//! the Type 1 fonts of TFM-based TeX fonts.
//!
//! A TeX font loaded from a TFM file is drawn with the Type 1 font its map
//! line names: `tfmname PSName "effects" <enc.enc <font.pfb`.

use std::collections::{HashMap, HashSet};

/// One line of the font map.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MapEntry {
    /// The TFM name.
    pub tfm: String,
    /// The PostScript name (the TFM name if the line has none).
    pub ps_name: String,
    /// The font descriptor's `/Flags`, if the line gives them.
    pub flags: Option<u32>,
    /// The encoding file, for `ReEncodeFont`.
    pub encoding: Option<String>,
    /// The font file to embed.
    pub font_file: Option<String>,
    /// `SlantFont` value.
    pub slant: Option<f64>,
    /// `ExtendFont` value.
    pub extend: Option<f64>,
}

/// How a map line or a map file changes the font map: the prefix of
/// `\pdfextension mapline` and `mapfile` (`+`, `=` or `-`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MapMode {
    /// `+`: adds entries for fonts without one (a map line without a
    /// prefix too).
    Add,
    /// `=`: adds entries, replacing those of fonts not used yet.
    Replace,
    /// `-`: removes the entries of fonts not used yet.
    Delete,
}

impl MapMode {
    /// The mode given by the prefix of `text`, if any, and the rest of it.
    pub fn split(text: &str) -> (Option<MapMode>, &str) {
        let text = text.trim_start();
        let mode = match text.as_bytes().first() {
            Some(b'+') => MapMode::Add,
            Some(b'=') => MapMode::Replace,
            Some(b'-') => MapMode::Delete,
            _ => return (None, text),
        };
        (Some(mode), &text[1..])
    }
}

/// A font map, indexed by TFM name. Lines are parsed when looked up, so
/// that reading `pdftex.map` (tens of thousands of lines) stays cheap.
#[derive(Clone, Debug, Default)]
pub struct FontMap {
    lines: HashMap<String, String>,
    /// The TFM names whose entry was looked up (by [`FontMap::get`]): their
    /// entries can no longer be replaced or removed.
    used: HashSet<String>,
    /// The map files read, in order.
    pub files: Vec<std::path::PathBuf>,
}

/// Whether `line` is a comment or blank (skipped in map files).
fn is_comment(line: &str) -> bool {
    line.is_empty() || matches!(line.as_bytes()[0], b'%' | b'#' | b';' | b'*')
}

impl FontMap {
    /// Indexes the lines of a map file (the first entry of a name wins).
    pub fn parse(text: &str) -> FontMap {
        let mut map = FontMap::default();
        map.merge(text);
        map
    }

    /// Adds the lines of a map file for the names without an entry yet,
    /// without checking them.
    pub fn merge(&mut self, text: &str) {
        for l in text.lines() {
            let l = l.trim_start();
            if is_comment(l) {
                continue;
            }
            if let Some(name) = l.split_whitespace().next() {
                self.lines
                    .entry(name.to_owned())
                    .or_insert_with(|| l.to_owned());
            }
        }
    }

    /// The entry for TFM font `tfm`. It is used from then on: map lines
    /// and files can no longer replace or remove it.
    pub fn get(&mut self, tfm: &str) -> Option<MapEntry> {
        let entry = check_map_line(self.lines.get(tfm)?).0?;
        if !self.used.contains(tfm) {
            self.used.insert(tfm.to_owned());
        }
        Some(entry)
    }

    /// Applies map line `line` (without its prefix) in mode `mode`.
    /// Returns the warnings, as LuaTeX words them (observed).
    pub fn apply_line(&mut self, line: &str, mode: MapMode) -> Vec<String> {
        let line = line.trim();
        if is_comment(line) {
            return Vec::new();
        }
        let (entry, mut warnings) = check_map_line(line);
        let Some(entry) = entry else {
            return warnings;
        };
        let tfm = entry.tfm;
        let exists = self.lines.contains_key(&tfm);
        match mode {
            MapMode::Add if exists => {
                warnings.push(format!(
                    "entry for '{tfm}' already exists, duplicates ignored"
                ));
            }
            MapMode::Replace | MapMode::Delete if exists && self.used.contains(&tfm) => {
                warnings.push(format!(
                    "entry for '{tfm}' has been used, replace/delete not allowed"
                ));
            }
            MapMode::Add | MapMode::Replace => {
                self.lines.insert(tfm, line.to_owned());
            }
            MapMode::Delete => {
                self.lines.remove(&tfm);
            }
        }
        warnings
    }

    /// Applies the lines of a map file in mode `mode`; returns the
    /// warnings.
    pub fn apply_file(&mut self, text: &str, mode: MapMode) -> Vec<String> {
        text.lines()
            .flat_map(|l| self.apply_line(l, mode))
            .collect()
    }
}

/// Parses one map line (ignoring what [`check_map_line`] reports).
pub fn parse_map_line(line: &str) -> Option<MapEntry> {
    check_map_line(line).0
}

/// The longest prefix of `s` that C's `strtod` reads as a number (decimal
/// with an optional exponent, or hexadecimal), and its length.
fn number_prefix(s: &str) -> Option<(f64, usize)> {
    let b = s.as_bytes();
    let mut i = 0;
    if matches!(b.first(), Some(b'+' | b'-')) {
        i = 1;
    }
    let neg = b.first() == Some(&b'-');
    if b.get(i) == Some(&b'0') && matches!(b.get(i + 1), Some(b'x' | b'X')) {
        let digits = b[i + 2..]
            .iter()
            .take_while(|c| c.is_ascii_hexdigit())
            .count();
        if digits > 0 {
            let v = u64::from_str_radix(&s[i + 2..i + 2 + digits], 16).unwrap_or(u64::MAX) as f64;
            return Some((if neg { -v } else { v }, i + 2 + digits));
        }
        // "0x" alone reads as 0.
        return Some((0.0, i + 1));
    }
    let start = i;
    let int = b[i..].iter().take_while(|c| c.is_ascii_digit()).count();
    i += int;
    let mut frac = 0;
    if b.get(i) == Some(&b'.') {
        frac = b[i + 1..].iter().take_while(|c| c.is_ascii_digit()).count();
        if int + frac > 0 {
            i += 1 + frac;
        }
    }
    if int + frac == 0 {
        return None;
    }
    if matches!(b.get(i), Some(b'e' | b'E')) {
        let mut j = i + 1;
        if matches!(b.get(j), Some(b'+' | b'-')) {
            j += 1;
        }
        let exp = b[j..].iter().take_while(|c| c.is_ascii_digit()).count();
        if exp > 0 {
            i = j + exp;
        }
    }
    let v: f64 = s[start..i].parse().ok()?;
    Some((if neg { -v } else { v }, i))
}

/// A value in thousandths as LuaTeX prints it in map warnings: up to
/// three decimals, without trailing zeros.
fn show_thousandths(v: i64) -> String {
    let sign = if v < 0 { "-" } else { "" };
    let (int, frac) = (v.unsigned_abs() / 1000, v.unsigned_abs() % 1000);
    if frac == 0 {
        format!("{sign}{int}")
    } else {
        let f = format!("{frac:03}");
        format!("{sign}{int}.{}", f.trim_end_matches('0'))
    }
}

/// Parses one map line: `tfmname [PSName] [flags] ["specials"]
/// [<encoding.enc] [<fontfile]`. Returns the entry, or `None` for an
/// invalid line, and the warnings, worded as LuaTeX's (observed).
pub fn check_map_line(line: &str) -> (Option<MapEntry>, Vec<String>) {
    let mut e = MapEntry::default();
    let mut warnings = Vec::new();
    let mut rest = line.trim();
    let mut words = 0;
    while !rest.is_empty() {
        if let Some(r) = rest.strip_prefix('"') {
            let Some(end) = r.find('"') else {
                warnings.push(format!(
                    "invalid entry for '{}': closing quote missing",
                    e.tfm
                ));
                return (None, warnings);
            };
            read_specials(&r[..end], &mut e, &mut warnings);
            rest = r[end + 1..].trim_start();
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
            if words == 0 {
                e.tfm = word.to_owned();
            } else if !word.is_empty() && word.bytes().all(|c| c.is_ascii_digit()) {
                if e.flags.is_none() {
                    e.flags = word.parse().ok();
                }
            } else if words == 1 {
                e.ps_name = word.to_owned();
            }
            words += 1;
        }
    }
    let invalid = |msg: String| format!("invalid entry for '{}': {msg}", e.tfm);
    let thousandths = |v: Option<f64>| v.map_or(0, |v| (v * 1000.0).round() as i64);
    let slant = thousandths(e.slant);
    if slant.abs() > 2000 {
        // Sic, "to large" (observed).
        let v = show_thousandths(slant);
        warnings.push(invalid(format!("value '{v}' is to large for SlantFont")));
        return (None, warnings);
    }
    let extend = thousandths(e.extend);
    if extend.abs() > 5000 {
        let v = show_thousandths(extend);
        warnings.push(invalid(format!("value '{v}' is too large for ExtendFont")));
        return (None, warnings);
    }
    if e.ps_name.is_empty() && e.font_file.is_none() {
        warnings.push(invalid("both ps_name and font file missing".to_owned()));
        return (None, warnings);
    }
    if e.ps_name.is_empty() {
        e.ps_name = e.tfm.clone();
    }
    (Some(e), warnings)
}

/// Reads the specials of a map line (the text between the quotes): a
/// number followed by `SlantFont` or `ExtendFont` sets that effect (the
/// last one counts); other words are ignored, but a number followed by
/// another name is reported (observed).
fn read_specials(text: &str, e: &mut MapEntry, warnings: &mut Vec<String>) {
    let mut rest = text.trim_start();
    let next_word = |rest: &mut &str| -> String {
        let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
        let w = rest[..end].to_owned();
        *rest = rest[end..].trim_start();
        w
    };
    while !rest.is_empty() {
        let word = next_word(&mut rest);
        let Some((v, n)) = number_prefix(&word) else {
            continue;
        };
        // The name follows the number in the same word, or is the next
        // word.
        let name = if n < word.len() {
            word[n..].to_owned()
        } else {
            next_word(&mut rest)
        };
        match name.as_str() {
            "SlantFont" => e.slant = Some(v),
            "ExtendFont" => e.extend = Some(v),
            _ => warnings.push(format!(
                "invalid entry for '{}': unknown name '{name}' ignored",
                e.tfm
            )),
        }
    }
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
        let f = parse_map_line("cmbx10 CMBX10 4 \" .167 SlantFont \"").unwrap();
        assert_eq!((f.flags, f.slant), (Some(4), Some(0.167)));
    }

    #[test]
    fn map_line_checks() {
        let warnings = |l: &str| check_map_line(l).1;
        let valid = |l: &str| check_map_line(l).0.is_some();
        assert_eq!(
            warnings("cmsl10"),
            ["invalid entry for 'cmsl10': both ps_name and font file missing"]
        );
        assert!(valid("cmr10 <cmr10.pfb") && valid("cmr10 CMR10"));
        // The last value counts; values are rounded to thousandths.
        assert!(!valid("x X \"0.5 SlantFont 3 SlantFont\" <x.pfb"));
        assert!(valid("x X \"3 SlantFont 0.5 SlantFont\" <x.pfb"));
        assert!(valid("x X \"2.0004 SlantFont\" <x.pfb"));
        assert_eq!(
            warnings("x X \"2.0005 SlantFont\" <x.pfb"),
            ["invalid entry for 'x': value '2.001' is to large for SlantFont"]
        );
        assert_eq!(
            warnings("x X \"1e2 ExtendFont\" <x.pfb"),
            ["invalid entry for 'x': value '100' is too large for ExtendFont"]
        );
        assert!(valid("x X \"-5 ExtendFont\" <x.pfb"));
        assert_eq!(
            warnings("x X \".3 SlantFont <x.pfb"),
            ["invalid entry for 'x': closing quote missing"]
        );
        // Unknown names after a number are reported, the entry kept.
        let (e, w) = check_map_line("x X \" 1 2 .5.5 ExtendFont Foo 0x2 ExtendFont\" <x.pfb");
        assert_eq!(e.and_then(|e| e.extend), Some(2.0));
        assert_eq!(
            w,
            [
                "invalid entry for 'x': unknown name '2' ignored",
                "invalid entry for 'x': unknown name '.5' ignored"
            ]
        );
    }

    #[test]
    fn map_modes() {
        let mut m = FontMap::parse("cmr10 CMR10 <cmr10.pfb\ncmbx10 CMBX10 <cmbx10.pfb\n");
        let slanted = "cmr10 CMR10 \" .2 SlantFont \" <cmr10.pfb";
        assert_eq!(
            m.apply_line(slanted, MapMode::Add),
            ["entry for 'cmr10' already exists, duplicates ignored"]
        );
        assert!(m.apply_line(slanted, MapMode::Replace).is_empty());
        assert_eq!(m.get("cmr10").unwrap().slant, Some(0.2));
        // Used: no longer replaced or removed.
        assert_eq!(
            m.apply_line("cmr10 CMR10 <cmr10.pfb", MapMode::Delete),
            ["entry for 'cmr10' has been used, replace/delete not allowed"]
        );
        assert!(
            m.apply_line("cmbx10 CMBX10 <cmbx10.pfb", MapMode::Delete)
                .is_empty()
        );
        assert!(m.get("cmbx10").is_none());
        // A file: comments skipped, duplicates within it reported.
        let w = m.apply_file("% c\ncmtt10 CMTT10\ncmtt10 X <x.pfb\n", MapMode::Add);
        assert_eq!(w, ["entry for 'cmtt10' already exists, duplicates ignored"]);
        assert_eq!(MapMode::split(" =x"), (Some(MapMode::Replace), "x"));
        assert_eq!(MapMode::split("x.map"), (None, "x.map"));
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
}
