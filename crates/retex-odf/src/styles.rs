//! Fonts and automatic styles, and XML helpers.

use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;

use retex_flow::{Align, Border, Case, Font, Generic, NumberFormat, TextStyle, fixed_pitch};
use retex_font::font::OpenTypeFont;

/// A font's file.
pub struct FontFile {
    /// The file's bytes.
    pub data: Vec<u8>,
    /// The weight of an instance of a variable font (400 is regular, 700
    /// bold), whose name does not say it.
    pub weight: Option<f64>,
}

impl From<Vec<u8>> for FontFile {
    fn from(data: Vec<u8>) -> FontFile {
        FontFile { data, weight: None }
    }
}

/// The weight from which an instance of a variable font is bold.
const BOLD_WEIGHT: f64 = 600.0;

/// A font as the document's styles use it.
pub struct FontFace {
    /// The name of its `style:font-face` declaration.
    pub decl: String,
    pub family: String,
    pub bold: bool,
    pub italic: bool,
    /// The ascent and descent of a line, in ems.
    pub ascent: f64,
    pub descent: f64,
    /// The font file to embed, and its name in the package.
    pub file: Option<(String, Vec<u8>)>,
    /// The glyph of each character, and the small and petite capitals
    /// (OpenType features `smcp`, `pcap`) that replace a glyph; the
    /// superior and inferior glyphs (`sups`; `subs`, `sinf`).
    cmap: Option<retex_font::cmap::Cmap>,
    /// The advance of each glyph, in ems.
    advances: Vec<f32>,
    /// The width of a space, in ems, if the font's file is known.
    pub space: Option<f64>,
    small_caps: HashSet<(u16, u16)>,
    /// Whether the font's lowercase letters are small capitals (Latin
    /// Modern Roman Caps).
    capitals: bool,
    superiors: HashSet<(u16, u16)>,
    inferiors: HashSet<(u16, u16)>,
}

impl FontFace {
    pub fn new(ps_name: &str, file: Option<FontFile>) -> FontFace {
        let lower = ps_name.to_ascii_lowercase();
        let style_of = |s: &str| {
            let s = s.to_ascii_lowercase();
            (
                s.contains("bold") || s.contains("black") || s.contains("heavy"),
                s.contains("italic") || s.contains("oblique"),
            )
        };
        if let Some(FontFile { mut data, weight }) = file
            && let Ok(f) = OpenTypeFont::parse(&data, 0)
        {
            let family = f.name(1).unwrap_or(ps_name).to_owned();
            let (bold, italic) = style_of(f.name(2).unwrap_or(&lower));
            let bold = weight.map_or(bold, |w| w >= BOLD_WEIGHT);
            if bold && weight.is_some() {
                mark_bold(&mut data);
            }
            let upem = f64::from(f.units_per_em().max(1));
            let (asc, desc) = (f64::from(f.hhea.ascender), f64::from(f.hhea.descender));
            let small_caps = substitutions(&f, &[b"smcp", b"pcap"]);
            let superiors = substitutions(&f, &[b"sups"]);
            let inferiors = substitutions(&f, &[b"subs", b"sinf"]);
            let cmap = (!small_caps.is_empty() || !superiors.is_empty() || !inferiors.is_empty())
                .then(|| f.cmap.clone());
            let space = f
                .cmap
                .glyph(u32::from(b' '))
                .and_then(|g| f.hmtx.advances.get(usize::from(g)))
                .map(|w| f64::from(*w) / upem);
            let ext = if data.starts_with(b"OTTO") {
                "otf"
            } else {
                "ttf"
            };
            return FontFace {
                decl: family.clone(),
                family,
                bold,
                italic,
                ascent: asc / upem,
                descent: -desc / upem,
                file: Some((format!("Fonts/{}.{ext}", ps_name.replace(':', "-")), data)),
                cmap,
                advances: (0..f.hmtx.advances.len())
                    .map(|g| (f64::from(f.hmtx.advances[g]) / upem) as f32)
                    .collect(),
                space,
                small_caps,
                capitals: is_capitals(ps_name),
                superiors,
                inferiors,
            };
        }
        let family = ps_name.split('-').next().unwrap_or(ps_name).to_owned();
        let (bold, italic) = style_of(&lower);
        FontFace {
            decl: family.clone(),
            family,
            bold,
            italic,
            ascent: 0.8,
            descent: 0.2,
            file: None,
            cmap: None,
            advances: Vec::new(),
            space: None,
            small_caps: HashSet::new(),
            capitals: is_capitals(ps_name),
            superiors: HashSet::new(),
            inferiors: HashSet::new(),
        }
    }

    /// The advance of glyph `code` in ems, if the font's file is known.
    pub fn advance(&self, code: u32) -> Option<f64> {
        let w = self.advances.get(usize::try_from(code).ok()?);
        w.map(|w| f64::from(*w))
    }

    /// Whether character `c`, shown with glyph `code` (the CID of a font
    /// with an Identity encoding, the glyph's number), is a small
    /// capital of the font's lowercase letter: the text is the letter,
    /// the glyph the small (or petite) capital that `smcp` (`pcap`) puts
    /// for it.
    pub fn is_small_cap(&self, c: char, code: u32) -> bool {
        c.is_lowercase()
            && u16::try_from(code).is_ok_and(|code| {
                self.cmap
                    .as_ref()
                    .and_then(|m| m.glyph(c as u32))
                    .is_some_and(|g| self.small_caps.contains(&(g, code)))
            })
    }

    /// Whether character `c`, shown with glyph `code`, is a superior
    /// (`Some(true)`) or inferior (`Some(false)`) form of it: the glyph
    /// that `sups` (`subs`, `sinf`) puts for the character's (realscripts'
    /// `\textsuperscript` with an OpenType font, as kpfonts sets it).
    pub fn script(&self, c: char, code: u32) -> Option<bool> {
        let code = u16::try_from(code).ok()?;
        let g = self.cmap.as_ref()?.glyph(c as u32)?;
        if self.superiors.contains(&(g, code)) {
            Some(true)
        } else if self.inferiors.contains(&(g, code)) {
            Some(false)
        } else {
            None
        }
    }
}

/// Makes the tables of font file `data` say that the font is bold: the
/// bold instance of a variable font has the regular's, and LibreOffice
/// thickens a font that is not bold where the text is.
fn mark_bold(data: &mut [u8]) {
    let u32_at = |d: &[u8], at: usize| {
        let b = d.get(at..at + 4)?;
        Some(u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    };
    let tables = data
        .get(4..6)
        .map_or(0, |n| usize::from(n[0]) << 8 | usize::from(n[1]));
    for entry in (0..tables).map(|i| 12 + 16 * i) {
        let (Some(offset), Some(len)) = (u32_at(data, entry + 8), u32_at(data, entry + 12)) else {
            return;
        };
        let (offset, len) = (offset as usize, len as usize);
        let tag: [u8; 4] = match data.get(entry..entry + 4) {
            Some(t) => [t[0], t[1], t[2], t[3]],
            None => return,
        };
        let Some(table) = offset
            .checked_add(len)
            .and_then(|e| data.get_mut(offset..e))
        else {
            return;
        };
        match &tag {
            b"OS/2" if len >= 64 => {
                // usWeightClass; fsSelection: BOLD, not REGULAR.
                table[4..6].copy_from_slice(&700u16.to_be_bytes());
                table[63] = table[63] & !0x40 | 0x20;
            }
            // macStyle.
            b"head" if len >= 46 => table[45] |= 1,
            _ => continue,
        }
        // The table's checksum (that of `head` without the file's, which
        // is left as it is: readers do not check it).
        let sum = table.chunks(4).enumerate().fold(0u32, |sum, (i, c)| {
            let mut word = [0; 4];
            word[..c.len()].copy_from_slice(c);
            let skipped = &tag == b"head" && i == 2;
            sum.wrapping_add(if skipped { 0 } else { u32::from_be_bytes(word) })
        });
        data[entry + 4..entry + 8].copy_from_slice(&sum.to_be_bytes());
    }
}

/// Whether a font's name says that its lowercase letters are small
/// capitals: `LMRomanCaps10-Regular`, `CMCSC10`, `Alegreya SC`.
fn is_capitals(ps_name: &str) -> bool {
    let name = ps_name.split('-').next().unwrap_or(ps_name);
    name.contains("Caps") || name.ends_with("SC") || name.to_ascii_uppercase().starts_with("CMCSC")
}

/// The single substitutions of a font's features `tags` (`smcp` and
/// `pcap`: the glyphs and their small, or petite, capitals).
fn substitutions(f: &OpenTypeFont, tags: &[&[u8; 4]]) -> HashSet<(u16, u16)> {
    use retex_font::layout::GsubSubtable;
    let mut out = HashSet::new();
    let Some(gsub) = &f.gsub else {
        return out;
    };
    for feature in gsub.features.iter().filter(|f| tags.contains(&&f.tag.0)) {
        for &l in &feature.lookups {
            let Some(lookup) = gsub.lookups.get(usize::from(l)) else {
                continue;
            };
            for sub in &lookup.subtables {
                match sub {
                    GsubSubtable::SingleDelta { coverage, delta } => {
                        for g in coverage.glyphs() {
                            out.insert((g, g.wrapping_add(*delta as u16)));
                        }
                    }
                    GsubSubtable::SingleList {
                        coverage,
                        substitutes,
                    } => {
                        for (g, s) in coverage.glyphs().into_iter().zip(substitutes) {
                            out.insert((g, *s));
                        }
                    }
                    // (Libertinus has its small capitals so.)
                    GsubSubtable::Multiple {
                        coverage,
                        sequences,
                    } => {
                        for (g, s) in coverage.glyphs().into_iter().zip(sequences) {
                            if let [s] = s[..] {
                                out.insert((g, s));
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
    }
    out
}

/// The fonts of a document, by PostScript name.
pub struct Fonts<'a> {
    pub faces: HashMap<String, FontFace>,
    find: &'a dyn Fn(&str) -> Option<FontFile>,
}

impl<'a> Fonts<'a> {
    pub fn new(find: &'a dyn Fn(&str) -> Option<FontFile>) -> Fonts<'a> {
        Fonts {
            faces: HashMap::new(),
            find,
        }
    }

    pub fn get(&mut self, ps_name: &str) -> &FontFace {
        let find = self.find;
        self.faces.entry(ps_name.to_owned()).or_insert_with(|| {
            // The TrueType versions of Computer Modern found on systems
            // (BaKoMa's) have their glyphs at other characters.
            let data = if computer_modern(ps_name) {
                substitute(ps_name).and_then(|s| find(&s))
            } else {
                find(ps_name).or_else(|| substitute(ps_name).and_then(|s| find(&s)))
            };
            FontFace::new(ps_name, data)
        })
    }

    /// The font files to embed: name in the package, media type and data,
    /// by name.
    pub fn files(&self) -> Vec<(String, &'static str, Vec<u8>)> {
        let mut out: Vec<_> = self
            .chosen()
            .into_iter()
            .filter_map(|f| f.file.clone())
            .map(|(path, data)| (path, "application/x-font-otf", data))
            .collect();
        out.sort_by(|a, b| a.0.cmp(&b.0));
        out.dedup_by(|a, b| a.0 == b.0);
        out
    }

    /// The fonts by name, those with a file once for each family and
    /// style: the instances of a variable font for each size of text, of
    /// slightly different weights, are one font.
    fn chosen(&self) -> Vec<&FontFace> {
        let mut names: Vec<&String> = self.faces.keys().collect();
        names.sort();
        let mut seen = HashSet::new();
        names
            .into_iter()
            .map(|n| &self.faces[n])
            .filter(|f| f.file.is_none() || seen.insert((&f.decl, f.bold, f.italic)))
            .collect()
    }

    /// The fonts as declared: once each, those with files first where a
    /// name has both.
    pub fn declared(&self) -> Vec<Font> {
        let mut out: Vec<Font> = Vec::new();
        for f in self.chosen() {
            if f.file.is_none() && out.iter().any(|d| d.family == f.decl) {
                continue;
            }
            // What kind it is, for the font that replaces it where it is
            // not embedded.
            let name = f.family.to_ascii_lowercase();
            let is = |words: &[&str]| words.iter().any(|k| name.contains(k));
            let generic = if is(&["sans", "helvet", "arial", "cmss"]) {
                Generic::SansSerif
            } else {
                Generic::Serif
            };
            out.push(Font {
                family: f.decl.clone(),
                bold: f.bold,
                italic: f.italic,
                generic,
                fixed: fixed_pitch(&f.decl) || fixed_pitch(&f.family),
                resource: f.file.as_ref().map(|(path, _)| path.clone()),
            });
        }
        out
    }

    /// The `style:font-face` declarations.
    pub fn decls(&self) -> String {
        font_decls(&self.declared())
    }
}

/// The `style:font-face` declarations of `fonts`.
pub fn font_decls(fonts: &[Font]) -> String {
    let mut out = String::new();
    for f in fonts {
        let (generic, src) = match &f.resource {
            Some(path) => (
                "",
                format!(
                    "<svg:font-face-src><svg:font-face-uri xlink:href=\"{}\" xlink:type=\"simple\"><svg:font-face-format svg:string=\"{}\"/></svg:font-face-uri></svg:font-face-src>",
                    escape(path),
                    if path.ends_with(".otf") {
                        "opentype"
                    } else {
                        "truetype"
                    }
                ),
            ),
            None => (
                match f.generic {
                    _ if f.fixed => {
                        " style:font-family-generic=\"modern\" style:font-pitch=\"fixed\""
                    }
                    Generic::SansSerif => " style:font-family-generic=\"swiss\"",
                    Generic::Serif => " style:font-family-generic=\"roman\"",
                },
                String::new(),
            ),
        };
        let _ = writeln!(
            out,
            "<style:font-face style:name=\"{0}\" svg:font-family=\"&apos;{0}&apos;\" svg:font-weight=\"{1}\" svg:font-style=\"{2}\"{generic}>{src}</style:font-face>",
            escape(&f.family),
            if f.bold { "bold" } else { "normal" },
            if f.italic { "italic" } else { "normal" },
        );
    }
    out
}

/// Whether a font is one of Computer Modern's or the AMS's Type 1 fonts
/// (`CMR10`, `CMMI7`, `MSBM10`, ...).
fn computer_modern(ps_name: &str) -> bool {
    let n = ps_name.to_ascii_uppercase();
    let letters = n.trim_end_matches(|c: char| c.is_ascii_digit());
    letters.len() < n.len()
        && ["CM", "MSAM", "MSBM", "EUFM", "EUSM", "EURM"]
            .iter()
            .any(|p| letters.starts_with(p))
}

/// A font with the metrics of a font that has no OpenType file (the URW
/// Type 1 fonts of `times`, `helvet`, ..., the PDF's base fonts): TeX
/// Gyre's; Computer Modern's text fonts: Latin Modern's; by PostScript
/// name.
fn substitute(ps_name: &str) -> Option<String> {
    if computer_modern(ps_name) {
        let n = ps_name.to_ascii_uppercase();
        let letters = n.trim_end_matches(|c: char| c.is_ascii_digit());
        let size: u32 = n[letters.len()..].parse().ok()?;
        let (family, style, sizes): (&str, &str, &[u32]) = match letters {
            "CMR" => ("LMRoman", "Regular", &[5, 6, 7, 8, 9, 10, 12, 17]),
            "CMBX" => ("LMRoman", "Bold", &[5, 6, 7, 8, 9, 10, 12]),
            "CMTI" => ("LMRoman", "Italic", &[7, 8, 9, 10, 12]),
            "CMSL" => ("LMRoman", "Oblique", &[8, 9, 10, 12]),
            "CMBXTI" => ("LMRoman", "BoldItalic", &[10]),
            "CMCSC" => ("LMRomanCaps", "Regular", &[10]),
            "CMTT" => ("LMMono", "Regular", &[8, 9, 10, 12]),
            "CMSS" => ("LMSans", "Regular", &[8, 9, 10, 12, 17]),
            "CMSSBX" => ("LMSans", "Bold", &[10]),
            _ => return None,
        };
        let size = sizes
            .iter()
            .min_by_key(|s| s.abs_diff(size))
            .copied()
            .unwrap_or(10);
        return Some(format!("{family}{size}-{style}"));
    }
    let (family, style) = ps_name.split_once('-').unwrap_or((ps_name, ""));
    let gyre = match family {
        "NimbusRomNo9L" | "Times" | "NimbusRoman" => "TeXGyreTermes",
        "NimbusSanL" | "Helvetica" | "NimbusSans" => "TeXGyreHeros",
        "NimbusMonL" | "Courier" | "NimbusMono" | "NimbusMonoPS" => "TeXGyreCursor",
        "URWPalladioL" | "Palatino" => "TeXGyrePagella",
        "URWBookmanL" | "Bookman" => "TeXGyreBonum",
        "CenturySchL" | "NewCenturySchlbk" => "TeXGyreSchola",
        "URWChanceryL" | "ZapfChancery" => "TeXGyreChorus",
        "URWGothicL" | "AvantGarde" => "TeXGyreAdventor",
        _ => return None,
    };
    let s = style.to_ascii_lowercase();
    let bold = s.contains("medi") || s.contains("bold") || s.contains("demi");
    let italic = s.contains("ital") || s.contains("obli");
    let style = match (bold, italic) {
        (true, true) => "BoldItalic",
        (true, false) => "Bold",
        (false, true) => "Italic",
        (false, false) => "Regular",
    };
    Some(format!("{gyre}-{style}"))
}

/// Automatic styles of one family, shared by equal properties.
pub struct StyleSet {
    /// The style family (empty: list styles).
    family: &'static str,
    prefix: &'static str,
    keys: HashMap<String, String>,
    pub xml: String,
}

impl StyleSet {
    pub fn new(family: &'static str, prefix: &'static str) -> StyleSet {
        StyleSet {
            family,
            prefix,
            keys: HashMap::new(),
            xml: String::new(),
        }
    }

    /// List styles (`text:list-style`).
    pub fn new_list(prefix: &'static str) -> StyleSet {
        StyleSet::new("", prefix)
    }

    /// The name of the style with the elements `body` (its properties).
    pub fn get(&mut self, body: String) -> String {
        self.style(None, None, body)
    }

    /// The name of the style with the elements `body` whose parent is
    /// the common style `parent`; a paragraph style that starts a page of
    /// master page `master`.
    pub fn get_child_on(&mut self, parent: &str, master: Option<&str>, body: String) -> String {
        self.style(Some(parent), master, body)
    }

    fn style(&mut self, parent: Option<&str>, master: Option<&str>, body: String) -> String {
        let key = match parent {
            Some(p) => format!("{p}|{}|{body}", master.unwrap_or("")),
            None => body.clone(),
        };
        if let Some(n) = self.keys.get(&key) {
            return n.clone();
        }
        let name = format!("{}{}", self.prefix, self.keys.len() + 1);
        if self.family.is_empty() {
            let _ = writeln!(
                self.xml,
                "<text:list-style style:name=\"{name}\">{body}</text:list-style>"
            );
        } else {
            let mut parent = parent.map_or(String::new(), |p| {
                format!(" style:parent-style-name=\"{}\"", escape(p))
            });
            if let Some(m) = master {
                let _ = write!(parent, " style:master-page-name=\"{}\"", escape(m));
            }
            let _ = writeln!(
                self.xml,
                "<style:style style:name=\"{name}\" style:family=\"{}\"{parent}>{body}</style:style>",
                self.family
            );
        }
        self.keys.insert(key, name.clone());
        name
    }
}

/// The text properties of text in `face` at `size`, raised by `raise`
/// points; its lowercase letters as small capitals.
pub fn text_props(
    face: &FontFace,
    size: f64,
    color: [f64; 3],
    raise: f64,
    small_caps: bool,
    tracking: f64,
) -> String {
    let mut xml = text_xml(&text_style(face, size, color, raise, small_caps));
    if tracking != 0.0
        && let Some(end) = xml.rfind("/>")
    {
        xml.insert_str(end, &format!(" fo:letter-spacing=\"{}\"", pt(tracking)));
    }
    xml
}

/// The style of text in `face` at `size`, raised by `raise` points; its
/// lowercase letters as small capitals.
pub fn text_style(
    face: &FontFace,
    size: f64,
    color: [f64; 3],
    raise: f64,
    small_caps: bool,
) -> TextStyle {
    TextStyle {
        family: Some(face.decl.clone()),
        size: Some(thousandth(size)),
        color: Some(hex(color)),
        bold: face.bold,
        italic: face.italic,
        small_caps: small_caps || face.capitals,
        // (Not -0.)
        raise: (raise / size.max(1e-6) * 100.0).round() / 100.0 + 0.0,
        ..TextStyle::default()
    }
}

/// The style of the raised number of a footnote whose font is not known:
/// that of the text around it.
pub fn superior() -> TextStyle {
    TextStyle {
        raise: 0.33,
        ..TextStyle::default()
    }
}

/// A text style as ODF's text properties.
pub fn text_xml(s: &TextStyle) -> String {
    let Some(family) = &s.family else {
        let extras = text_extras(s);
        return if extras.is_empty() {
            extras
        } else {
            format!("<style:text-properties{extras}/>")
        };
    };
    let mut props = format!(
        "<style:text-properties style:font-name=\"{}\" fo:font-size=\"{}\" fo:color=\"{}\" fo:font-weight=\"{}\" fo:font-style=\"{}\"",
        escape(family),
        pt(s.size.unwrap_or(10.0)),
        s.color.as_deref().unwrap_or("#000000"),
        if s.bold { "bold" } else { "normal" },
        if s.italic { "italic" } else { "normal" },
    );
    props.push_str(&text_extras(s));
    props.push_str("/>");
    props
}

/// The properties of a text style beyond its font, size, colour, weight
/// and shape, as attributes.
pub fn text_extras(s: &TextStyle) -> String {
    if s.family.is_none() {
        return if s.raise > 0.0 {
            " style:text-position=\"super 58%\"".to_owned()
        } else {
            String::new()
        };
    }
    let mut props = String::new();
    // (The font of "complex" scripts is another attribute.)
    if s.rtl
        && let Some(family) = &s.family
    {
        let _ = write!(
            props,
            " style:font-name-complex=\"{}\" style:font-size-complex=\"{}\" style:font-weight-complex=\"{}\" style:font-style-complex=\"{}\"",
            escape(family),
            pt(s.size.unwrap_or(10.0)),
            if s.bold { "bold" } else { "normal" },
            if s.italic { "italic" } else { "normal" },
        );
    }
    if s.raise != 0.0 {
        let _ = write!(
            props,
            " style:text-position=\"{}% 100%\"",
            (s.raise * 100.0).round()
        );
    }
    if s.small_caps {
        props.push_str(" fo:font-variant=\"small-caps\"");
    }
    if s.underline {
        props.push_str(" style:text-underline-style=\"solid\" style:text-underline-width=\"auto\" style:text-underline-color=\"font-color\"");
    }
    if let Some(Border {
        width,
        color,
        padding,
        background,
    }) = &s.border
    {
        if let Some(back) = background {
            let _ = write!(props, " fo:background-color=\"{back}\"");
        }
        if *width > 0.0 {
            let _ = write!(
                props,
                " loext:border=\"{} solid {color}\" loext:padding=\"{}\"",
                pt(*width),
                pt(*padding)
            );
        }
    }
    if let Some(case) = s.case {
        let case = match case {
            Case::Upper => "uppercase",
            Case::Lower => "lowercase",
        };
        let _ = write!(props, " fo:text-transform=\"{case}\"");
    }
    props
}

/// The number format of ODF's code `code` (`1`, `a`, `A`, `i`, `I`).
pub fn number_format(code: &str) -> NumberFormat {
    match code {
        "i" => NumberFormat::LowerRoman,
        "I" => NumberFormat::UpperRoman,
        "a" => NumberFormat::LowerAlpha,
        "A" => NumberFormat::UpperAlpha,
        _ => NumberFormat::Arabic,
    }
}

/// The name of an alignment in ODF and CSS.
pub fn align_name(align: Align) -> &'static str {
    match align {
        Align::Start => "start",
        Align::Center => "center",
        Align::End => "end",
        Align::Justify => "justify",
    }
}

/// ODF's code of a number format.
pub fn format_code(format: NumberFormat) -> &'static str {
    match format {
        NumberFormat::Arabic => "1",
        NumberFormat::LowerRoman => "i",
        NumberFormat::UpperRoman => "I",
        NumberFormat::LowerAlpha => "a",
        NumberFormat::UpperAlpha => "A",
    }
}

/// A length to a thousandth of a point, the precision of the documents.
pub fn thousandth(v: f64) -> f64 {
    // (As the decimals written, whatever the rounding of a half; not -0.)
    format!("{v:.3}").parse::<f64>().unwrap_or(0.0) + 0.0
}

/// A length in points.
pub fn pt(v: f64) -> String {
    let s = format!("{v:.3}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    format!("{}pt", if s == "-0" { "0" } else { s })
}

pub fn hex(c: [f64; 3]) -> String {
    let b = |v: f64| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    format!("#{:02x}{:02x}{:02x}", b(c[0]), b(c[1]), b(c[2]))
}

pub fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            c if (c as u32) < 0x20 && c != '\t' && c != '\n' => {}
            c => out.push(c),
        }
    }
    out
}

/// Text as paragraph content: runs of spaces as `text:s`.
pub fn text_content(s: &str) -> String {
    let mut out = String::new();
    let mut spaces = 0;
    let flush = |out: &mut String, spaces: &mut usize, at_start: bool| {
        match *spaces {
            0 => {}
            1 if !at_start => out.push(' '),
            k => {
                let _ = write!(out, "<text:s text:c=\"{k}\"/>");
            }
        }
        *spaces = 0;
    };
    for c in s.chars() {
        if c == ' ' {
            spaces += 1;
        } else {
            let at_start = out.is_empty();
            flush(&mut out, &mut spaces, at_start);
            out.push_str(&escape(&c.to_string()));
        }
    }
    let at_start = out.is_empty();
    flush(&mut out, &mut spaces, at_start);
    out
}
