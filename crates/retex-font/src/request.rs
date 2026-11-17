//! luaotfload font request syntax.
//!
//! With luaotfload, the file name given to `\font` is a *request*
//! (luaotfload manual, section 5):
//!
//! ```text
//! [path/to/file.otf](subfont):features
//! prefix:font name(subfont)/style:features
//! ```
//!
//! * `prefix` is `file:`, `name:`, `kpse:`, `path:` or `my:`; without a
//!   prefix (an "anonymous" request) the name is tried as a file and then as
//!   a font name.
//! * A bracketed name is a file name or path; any character but `]` may
//!   appear in it.
//! * `/B`, `/I`, `/BI` or `/IB` select bold, italic or both (XeTeX style).
//! * `(n)` selects a font of a collection.
//! * The features are a `;`-separated list of `+tag` (enable), `-tag`
//!   (disable), `key=value` and bare `tag` (enable). The keys `mode`,
//!   `script` and `language` select the processing mode and the OpenType
//!   script and language system.
//!
//! The size is not part of the request; TeX scans `at`/`scaled` itself and
//! hands the size to the loader separately.

use crate::Error;

/// How the font file is to be located.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum FontSource {
    /// A file name or path (bracketed requests, `file:`, `kpse:`,
    /// `path:`).
    File(String),
    /// A font name to look up in the font name database (`name:`).
    Name(String),
    /// An anonymous request: a file name if such a file exists, otherwise a
    /// font name.
    Any(String),
}

impl FontSource {
    /// The file or font name.
    pub fn name(&self) -> &str {
        match self {
            FontSource::File(s) | FontSource::Name(s) | FontSource::Any(s) => s,
        }
    }
}

/// The OpenType processing mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Mode {
    /// Features are applied to the node list (luaotfload's default).
    #[default]
    Node,
    /// Features are turned into TeX ligature/kern programs.
    Base,
    /// Shaping through HarfBuzz (`mode=harf`).
    Harf,
}

/// The value of a feature or option.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum FeatureValue {
    /// Enabled (`+tag`, `tag`, `tag=true`) or disabled (`-tag`,
    /// `tag=false`).
    Bool(bool),
    /// Any other value (`salt=2`, `color=FF0000`).
    Value(String),
}

/// The style selected by a `/B`, `/I`, `/BI` modifier.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Style {
    /// No modifier.
    #[default]
    Regular,
    /// `/B`.
    Bold,
    /// `/I`.
    Italic,
    /// `/BI` or `/IB`.
    BoldItalic,
}

/// A parsed font request.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct FontRequest {
    /// The request as written (this is what `\fontname` reports).
    pub raw: String,
    /// How to find the font.
    pub source: FontSource,
    /// The style modifier.
    pub style: Style,
    /// The subfont selector of a collection (`(0)`, `(CambriaMath)`).
    pub subfont: Option<String>,
    /// The processing mode (`mode=`).
    pub mode: Mode,
    /// The OpenType script (`script=`), lowercase as given; `None` means
    /// the default (`dflt`).
    pub script: Option<String>,
    /// The OpenType language (`language=`); `None` means `dflt`.
    pub language: Option<String>,
    /// Feature settings in the order given (`+liga`, `-kern`, `salt=2`).
    /// Keys `mode`, `script` and `language` are not included.
    pub features: Vec<(String, FeatureValue)>,
}

/// Option keys that are not OpenType features.
const OPTION_KEYS: &[&str] = &[
    "color",
    "embolden",
    "letterspace",
    "kernfactor",
    "protrusion",
    "expansion",
    "slant",
    "extend",
    "squeeze",
    "fallback",
    "multiscript",
    "axis",
    "instance",
    "shaper",
    "featurefile",
    "mathfontdimen",
];

/// Splits a feature list at `;` and `,`, but not within braces
/// (`axis={wght=300,wdth=75}`).
fn split_features(s: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut depth = 0usize;
    let mut start = 0;
    for (i, c) in s.char_indices() {
        match c {
            '{' => depth += 1,
            '}' => depth = depth.saturating_sub(1),
            ';' | ',' if depth == 0 => {
                out.push(&s[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    out.push(&s[start..]);
    out
}

impl FontRequest {
    /// Parses a request string (as given to `\font`, without the
    /// surrounding quotes or braces).
    pub fn parse(raw: &str) -> Result<FontRequest, Error> {
        let s = raw.trim();
        let bracketed = s.starts_with('[');
        let (source, rest) = if let Some(after) = s.strip_prefix('[') {
            // The matching `]`: a file name may have brackets of its own
            // (`Ubuntu[wdth,wght].ttf`, as variable fonts are named).
            let mut depth = 0usize;
            let end = after
                .char_indices()
                .find(|&(_, c)| {
                    match c {
                        '[' => depth += 1,
                        ']' if depth == 0 => return true,
                        ']' => depth -= 1,
                        _ => {}
                    }
                    false
                })
                .map(|(i, _)| i)
                .ok_or_else(|| Error::Request(format!("unterminated '[' in {raw:?}")))?;
            (
                FontSource::File(after[..end].to_string()),
                &after[end + 1..],
            )
        } else {
            let (prefix, body) = match s.find(':') {
                Some(i) => match &s[..i] {
                    "file" | "kpse" | "path" | "my" => (Some(true), &s[i + 1..]),
                    "name" => (Some(false), &s[i + 1..]),
                    _ => (None, s),
                },
                None => (None, s),
            };
            let end = body.find(':').unwrap_or(body.len());
            let name = body[..end].trim().to_string();
            let src = match prefix {
                Some(true) => FontSource::File(name),
                Some(false) => FontSource::Name(name),
                None => FontSource::Any(name),
            };
            (src, &body[end..])
        };
        let mut req = FontRequest {
            raw: raw.to_string(),
            source,
            style: Style::Regular,
            subfont: None,
            mode: Mode::Node,
            script: None,
            language: None,
            features: Vec::new(),
        };
        // Style modifier and subfont on the name part.
        let (name, style, subfont) = if bracketed {
            (req.source.name().to_string(), Style::Regular, None)
        } else {
            split_name(req.source.name())
        };
        req.style = style;
        let mut rest = rest;
        let mut subfont = subfont;
        // Bracketed requests carry the subfont after the bracket.
        if let Some(after) = rest.strip_prefix('(') {
            let end = after
                .find(')')
                .ok_or_else(|| Error::Request(format!("unterminated '(' in {raw:?}")))?;
            subfont = Some(after[..end].to_string());
            rest = &after[end + 1..];
        }
        req.subfont = subfont;
        req.source = match req.source {
            FontSource::File(_) => FontSource::File(name),
            FontSource::Name(_) => FontSource::Name(name),
            FontSource::Any(_) => FontSource::Any(name),
        };
        let rest = rest.trim();
        if !rest.is_empty() {
            let feats = rest
                .strip_prefix(':')
                .ok_or_else(|| Error::Request(format!("unexpected {rest:?} in {raw:?}")))?;
            for item in split_features(feats) {
                let item = item.trim();
                if item.is_empty() {
                    continue;
                }
                req.add_feature(item)?;
            }
        }
        Ok(req)
    }

    fn add_feature(&mut self, item: &str) -> Result<(), Error> {
        // `+ssty=0` (as unicode-math writes it) is `ssty=0`.
        if let Some(k) = item.strip_prefix('+')
            && k.contains('=')
        {
            return self.add_feature(k);
        }
        let (key, value) = if let Some(k) = item.strip_prefix('+') {
            (k.to_string(), FeatureValue::Bool(true))
        } else if let Some(k) = item.strip_prefix('-') {
            (k.to_string(), FeatureValue::Bool(false))
        } else if let Some((k, v)) = item.split_once('=') {
            let v = v.trim();
            let value = match v {
                "true" | "yes" => FeatureValue::Bool(true),
                "false" | "no" => FeatureValue::Bool(false),
                _ => FeatureValue::Value(v.to_string()),
            };
            (k.trim().to_string(), value)
        } else {
            (item.to_string(), FeatureValue::Bool(true))
        };
        match (key.as_str(), &value) {
            ("mode", FeatureValue::Value(v)) => {
                self.mode = match v.as_str() {
                    "node" => Mode::Node,
                    "base" => Mode::Base,
                    "harf" => Mode::Harf,
                    _ => return Err(Error::Request(format!("unknown mode {v:?}"))),
                };
            }
            ("script", FeatureValue::Value(v)) => self.script = Some(v.to_ascii_lowercase()),
            ("language", FeatureValue::Value(v)) => self.language = Some(v.to_ascii_lowercase()),
            _ => {
                self.features.retain(|(k, _)| *k != key);
                self.features.push((key, value));
            }
        }
        Ok(())
    }

    /// The setting of feature `tag`, if the request mentions it.
    pub fn feature(&self, tag: &str) -> Option<&FeatureValue> {
        self.features.iter().find(|(k, _)| k == tag).map(|(_, v)| v)
    }

    /// A numeric option (`extend=1.5`), if given and a number.
    pub fn number_option(&self, key: &str) -> Option<f64> {
        match self.feature(key) {
            Some(FeatureValue::Value(v)) => v.trim().parse::<f64>().ok().filter(|x| x.is_finite()),
            _ => None,
        }
    }

    /// The stroke width of `embolden=` at `size` (sp), as luaotfload sets
    /// a font table's `width` (with `mode` 2, fill and stroke): the value
    /// times the size in bp, times 10 (observed: `embolden=1` at 10pt
    /// gives 99.6264). LuaTeX rounds it to an integer.
    pub fn embolden_width(&self, size: i32) -> Option<f64> {
        let e = self.number_option("embolden")?;
        Some(e * f64::from(size) / 65536.0 * 10.0 * 72.0 / 72.27)
    }

    /// The OpenType feature settings (excluding options such as `color`).
    pub fn feature_settings(&self) -> impl Iterator<Item = (&str, &FeatureValue)> {
        self.features
            .iter()
            .filter(|(k, _)| !OPTION_KEYS.contains(&k.as_str()))
            .map(|(k, v)| (k.as_str(), v))
    }

    /// The non-feature options (`color=…`, `embolden=…`).
    pub fn options(&self) -> impl Iterator<Item = (&str, &FeatureValue)> {
        self.features
            .iter()
            .filter(|(k, _)| OPTION_KEYS.contains(&k.as_str()))
            .map(|(k, v)| (k.as_str(), v))
    }

    /// A key identifying the font that this request produces once the
    /// file is resolved: requests with equal keys (and equal sizes) yield
    /// the same font. luaotfload reuses the font id in that case, so
    /// `\fontname` keeps reporting the request that loaded it first. The
    /// key is built from the effective settings (defaults merged in), so
    /// `[f]`, `[f]:+liga` and `[f]:script=dflt` share one font.
    pub fn share_key(&self) -> String {
        let mut eff: std::collections::BTreeMap<&str, String> = crate::shape::DEFAULT_FEATURES
            .iter()
            .map(|&k| (k, "true".to_string()))
            .collect();
        // Normalization is on unless turned off (`-normalize`), which
        // changes the shaping.
        eff.insert("normalize", "true".to_string());
        for (k, v) in &self.features {
            let v = match v {
                FeatureValue::Bool(b) => b.to_string(),
                FeatureValue::Value(s) => s.clone(),
            };
            eff.insert(k.as_str(), v);
        }
        eff.retain(|_, v| v != "false");
        let f: Vec<String> = eff.iter().map(|(k, v)| format!("{k}={v}")).collect();
        format!(
            "{:?};{};{};{:?};{}",
            self.mode,
            self.script.as_deref().unwrap_or("dflt"),
            self.language.as_deref().unwrap_or("dflt"),
            self.subfont,
            f.join(";")
        )
    }
}

/// Splits `name(sub)/STYLE` into its parts.
fn split_name(name: &str) -> (String, Style, Option<String>) {
    let mut name = name.trim();
    let mut style = Style::Regular;
    if let Some(i) = name.rfind('/') {
        let st = match &name[i + 1..] {
            "B" => Some(Style::Bold),
            "I" => Some(Style::Italic),
            "BI" | "IB" => Some(Style::BoldItalic),
            _ => None,
        };
        if let Some(st) = st {
            style = st;
            name = &name[..i];
        }
    }
    let mut subfont = None;
    if name.ends_with(')')
        && let Some(i) = name.rfind('(')
    {
        subfont = Some(name[i + 1..name.len() - 1].to_string());
        name = &name[..i];
    }
    (name.trim().to_string(), style, subfont)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn variable_font_requests() {
        let r = FontRequest::parse(
            "[/f/Ubuntu[wdth,wght].ttf]:mode=node;axis={wght=300,wdth=75};instance={Condensed Light}",
        )
        .unwrap();
        assert_eq!(
            r.source,
            FontSource::File("/f/Ubuntu[wdth,wght].ttf".into())
        );
        assert_eq!(
            r.feature("axis"),
            Some(&FeatureValue::Value("{wght=300,wdth=75}".into()))
        );
        assert_eq!(
            r.feature("instance"),
            Some(&FeatureValue::Value("{Condensed Light}".into()))
        );
    }

    #[test]
    fn bracketed() {
        let r = FontRequest::parse("[lmroman10-regular]:+tlig;").unwrap();
        assert_eq!(r.source, FontSource::File("lmroman10-regular".into()));
        assert_eq!(r.features, [("tlig".into(), FeatureValue::Bool(true))]);
        assert_eq!(r.mode, Mode::Node);
        let r = FontRequest::parse("[/tmp/a:b.ttc](1):mode=base").unwrap();
        assert_eq!(r.source, FontSource::File("/tmp/a:b.ttc".into()));
        assert_eq!(r.subfont.as_deref(), Some("1"));
        assert_eq!(r.mode, Mode::Base);
    }

    #[test]
    fn prefixed() {
        let r =
            FontRequest::parse("file:lmroman10-regular:mode=node;script=latn;+liga;-kern").unwrap();
        assert_eq!(r.source, FontSource::File("lmroman10-regular".into()));
        assert_eq!(r.script.as_deref(), Some("latn"));
        assert_eq!(r.feature("liga"), Some(&FeatureValue::Bool(true)));
        assert_eq!(r.feature("kern"), Some(&FeatureValue::Bool(false)));
        let r = FontRequest::parse("name:Latin Modern Roman/B:+tlig;").unwrap();
        assert_eq!(r.source, FontSource::Name("Latin Modern Roman".into()));
        assert_eq!(r.style, Style::Bold);
        let r = FontRequest::parse("file:cambria.ttc(CambriaMath)").unwrap();
        assert_eq!(r.subfont.as_deref(), Some("CambriaMath"));
    }

    #[test]
    fn anonymous() {
        let r = FontRequest::parse("lmroman10-regular:+tlig;").unwrap();
        assert_eq!(r.source, FontSource::Any("lmroman10-regular".into()));
        let r = FontRequest::parse("Latin Modern Roman:clig=true;kern=false;salt=2").unwrap();
        assert_eq!(r.source, FontSource::Any("Latin Modern Roman".into()));
        assert_eq!(r.feature("clig"), Some(&FeatureValue::Bool(true)));
        assert_eq!(r.feature("kern"), Some(&FeatureValue::Bool(false)));
        assert_eq!(r.feature("salt"), Some(&FeatureValue::Value("2".into())));
    }

    #[test]
    fn share_keys() {
        let a = FontRequest::parse("[lmroman10-regular]:+tlig;").unwrap();
        let b = FontRequest::parse("lmroman10-regular:+tlig").unwrap();
        let c = FontRequest::parse("[lmroman10-regular]").unwrap();
        assert_eq!(a.share_key(), b.share_key());
        assert_ne!(a.share_key(), c.share_key());
        // Observed with luatex: these all share the font of `[f]`.
        for r in [
            "[lmroman10-regular]:+liga;",
            "[lmroman10-regular]:liga=true;kern=true",
            "[lmroman10-regular]:script=dflt",
            "[lmroman10-regular]:-liga;+liga",
        ] {
            assert_eq!(
                FontRequest::parse(r).unwrap().share_key(),
                c.share_key(),
                "{r}"
            );
        }
        let g = FontRequest::parse("[lmroman10-regular]:tlig=true").unwrap();
        assert_eq!(g.share_key(), a.share_key());
    }
}
