//! What keeps a PDF from being a PDF/X of a variant (ISO 15930-1 for
//! PDF/X-1a:2001, ISO 15930-7 for PDF/X-4): the checks `retex check`
//! runs on a PDF made by anything, and the tests on retex's own output.
//!
//! The checks are of the file's structure and resources, as preflight
//! profiles of the standard make them: the identification, the output
//! intent, the page boxes, the fonts, the colour spaces and transparency
//! the variant allows, and interactive content. Each kind of problem is
//! reported once, with the number of pages or objects.

use std::collections::BTreeMap;

use retex_pdf_reader::{Dict, Object, PdfFile};

use crate::Variant;
use crate::table::{Entry, Table};

/// A rule of the standard that the checks look at, under which their
/// problems are reported.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Rule {
    /// Encryption, the trailer's /ID, the PDF version, object streams.
    File,
    /// The PDF/X version, the title and Trapped, in the Info dictionary
    /// and the XMP metadata.
    Identification,
    /// The output intent and its ICC profile.
    OutputIntent,
    /// The MediaBox, TrimBox and BleedBox of every page.
    PageBoxes,
    /// Every font embedded.
    Fonts,
    /// The colour spaces the variant allows.
    Colour,
    /// No transparency (PDF/X-1a).
    Transparency,
    /// The images' compression and depth.
    Images,
    /// Optional content (layers).
    Layers,
    /// Forms, actions, JavaScript, annotations on the page, external
    /// files.
    Interactive,
    /// PostScript XObjects and transfer functions.
    DeviceDependent,
}

impl Rule {
    /// Every rule, in the order of a report.
    pub const ALL: [Rule; 11] = [
        Rule::File,
        Rule::Identification,
        Rule::OutputIntent,
        Rule::PageBoxes,
        Rule::Fonts,
        Rule::Colour,
        Rule::Transparency,
        Rule::Images,
        Rule::Layers,
        Rule::Interactive,
        Rule::DeviceDependent,
    ];

    /// The rule's name in records and the library (`output-intent`),
    /// the same for every variant.
    pub fn id(self) -> &'static str {
        match self {
            Rule::File => "file",
            Rule::Identification => "identification",
            Rule::OutputIntent => "output-intent",
            Rule::PageBoxes => "page-boxes",
            Rule::Fonts => "fonts",
            Rule::Colour => "colour",
            Rule::Transparency => "transparency",
            Rule::Images => "images",
            Rule::Layers => "layers",
            Rule::Interactive => "interactive",
            Rule::DeviceDependent => "device-dependent",
        }
    }

    /// The rule in words, for `variant`.
    pub fn title(self, variant: Variant) -> &'static str {
        let x1a = variant == Variant::X1a;
        match self {
            Rule::File if x1a => "file: not encrypted, an /ID, PDF 1.4 at most, no object streams",
            Rule::File => "file: not encrypted, an /ID, PDF 1.6 at most",
            Rule::Identification => "identification: PDF/X version, title, Trapped, XMP",
            Rule::OutputIntent => "output intent with its ICC profile",
            Rule::PageBoxes => "page boxes: a TrimBox, inside the BleedBox and MediaBox",
            Rule::Fonts => "fonts embedded",
            Rule::Colour if x1a => "colour: CMYK, gray and spot colours only",
            Rule::Colour => "colour: device RGB has an ICC profile",
            Rule::Transparency if x1a => "no transparency",
            Rule::Transparency => "transparency (allowed)",
            Rule::Images if x1a => "images: no JPEG 2000, no 16-bit, no LZW",
            Rule::Images => "images: no LZW",
            Rule::Layers if x1a => "no layers (optional content)",
            Rule::Layers => "layers: each configuration named, no AS",
            Rule::Interactive => "no forms, actions, JavaScript or annotations on the page",
            Rule::DeviceDependent => "no PostScript or transfer functions",
        }
    }
}

/// The problems of `pdf` as a PDF/X of `variant`, in words.
pub fn problems(pdf: &[u8], variant: Variant) -> Result<Vec<String>, crate::Error> {
    Ok(report(pdf, variant)?
        .into_iter()
        .flat_map(|(_, p)| p)
        .collect())
}

/// Every rule, with the problems of `pdf` under it (none: the rule is
/// met).
pub fn report(pdf: &[u8], variant: Variant) -> Result<Vec<(Rule, Vec<String>)>, crate::Error> {
    let file = PdfFile::parse(pdf).map_err(|e| crate::Error::Read(e.to_string()))?;
    let t = Table::read(&file)?;
    let mut out = Problems::default();
    if file.trailer().get(b"Encrypt").is_some() {
        out.add(Rule::File, "the file is encrypted");
    }
    if file.trailer().get(b"ID").is_none() {
        out.add(Rule::File, "the file has no /ID in its trailer");
    }
    let version = file.version();
    let allowed = match variant {
        Variant::X1a => (1, 4),
        Variant::X4 => (1, 6),
    };
    if version > allowed {
        out.add(
            Rule::File,
            &format!(
                "PDF {}.{} (a {} is PDF {}.{} at most)",
                version.0,
                version.1,
                variant.name(),
                allowed.0,
                allowed.1
            ),
        );
    }
    if variant == Variant::X1a && uses_object_streams(pdf) {
        out.add(
            Rule::File,
            "compressed object streams (PDF 1.5), which PDF/X-1a does not allow",
        );
    }
    identification(&t, variant, &mut out);
    pages(&t, &mut out);
    resources(&t, variant, &mut out);
    Ok(out.by_rule())
}

/// Problems, each counted, under their rule.
#[derive(Default)]
struct Problems(BTreeMap<(Rule, String), usize>);

impl Problems {
    fn add(&mut self, rule: Rule, s: &str) {
        *self.0.entry((rule, s.to_owned())).or_default() += 1;
    }

    fn by_rule(self) -> Vec<(Rule, Vec<String>)> {
        let mut all: Vec<(Rule, Vec<String>)> =
            Rule::ALL.iter().map(|&r| (r, Vec::new())).collect();
        for ((rule, s), n) in self.0 {
            let text = if n > 1 { format!("{s} ({n} times)") } else { s };
            if let Some(entry) = all.iter_mut().find(|(r, _)| *r == rule) {
                entry.1.push(text);
            }
        }
        all
    }
}

fn uses_object_streams(pdf: &[u8]) -> bool {
    pdf.windows(12)
        .any(|w| w == b"/Type/ObjStm" || w == b"/Type /ObjStm")
}

/// The Info dictionary, the XMP metadata and the output intent.
fn identification(t: &Table, variant: Variant, out: &mut Problems) {
    let info = t.info.and_then(|n| t.get(n)).and_then(Entry::dict);
    let info_str = |k: &[u8]| {
        info.and_then(|d| d.get(k)).and_then(|v| match v {
            Object::String(s) => Some(crate::meta::decode_string(s)),
            _ => None,
        })
    };
    let catalog = t.get(t.root).and_then(Entry::dict);
    let xmp = catalog
        .and_then(|c| c.get(b"Metadata"))
        .and_then(|m| match m {
            Object::Ref(n, _) => Some(*n),
            _ => None,
        })
        .and_then(|n| xmp_text(t, n));
    let trapped_info = info
        .and_then(|d| d.get(b"Trapped"))
        .and_then(Object::as_name)
        .map(|n| String::from_utf8_lossy(n).into_owned());
    match trapped_info.as_deref() {
        Some("True" | "False") => {}
        Some(_) => out.add(Rule::Identification, "Trapped is neither True nor False"),
        None if variant == Variant::X1a => out.add(
            Rule::Identification,
            "the Info dictionary has no Trapped key",
        ),
        None => {}
    }
    match variant {
        Variant::X1a => {
            match info_str(b"GTS_PDFXVersion") {
                Some(v) if v.starts_with("PDF/X-1") => {}
                Some(v) => out.add(
                    Rule::Identification,
                    &format!("the PDF/X version is '{v}', not PDF/X-1a"),
                ),
                None => out.add(
                    Rule::Identification,
                    "no PDF/X version (GTS_PDFXVersion) in the Info dictionary",
                ),
            }
            if info_str(b"Title").is_none_or(|s| s.trim().is_empty()) {
                out.add(Rule::Identification, "the document has no title");
            }
            if catalog.is_some_and(|c| c.get(b"OCProperties").is_some()) {
                out.add(
                    Rule::Layers,
                    "optional content (layers), which PDF/X-1a does not allow",
                );
            }
        }
        Variant::X4 => {
            let Some(x) = &xmp else {
                out.add(Rule::Identification, "no XMP metadata");
                return output_intent(t, catalog, out);
            };
            let version = x.split("GTS_PDFXVersion").skip(1).any(|rest| {
                let v = rest.trim_start_matches(['>', '=', '"', ' ']);
                v.starts_with("PDF/X-4")
            });
            if !version {
                out.add(
                    Rule::Identification,
                    "the XMP metadata does not name PDF/X-4 (pdfxid:GTS_PDFXVersion)",
                );
            }
            let trapped_xmp = ["True", "False"].into_iter().find(|v| {
                x.contains(&format!("Trapped>{v}<")) || x.contains(&format!("Trapped=\"{v}\""))
            });
            match (trapped_xmp, trapped_info.as_deref()) {
                (None, _) => out.add(Rule::Identification, "the XMP metadata has no pdf:Trapped"),
                (Some(a), Some(b)) if a != b => {
                    out.add(
                        Rule::Identification,
                        "Trapped differs between the Info dictionary and the XMP metadata",
                    );
                }
                _ => {}
            }
            if let Some(v) = info_str(b"GTS_PDFXVersion")
                && !v.starts_with("PDF/X-4")
            {
                out.add(
                    Rule::Identification,
                    "the Info dictionary names another PDF/X version than the XMP metadata",
                );
            }
            if let Some(oc) = catalog
                .and_then(|c| c.get(b"OCProperties"))
                .and_then(|o| t.dict(o))
            {
                let mut configs: Vec<&Object> = oc.get(b"D").into_iter().collect();
                if let Some(Object::Array(a)) = oc.get(b"Configs").and_then(|c| t.resolve(c)) {
                    configs.extend(a.iter());
                }
                for c in configs {
                    let Some(d) = t.dict(c) else { continue };
                    if d.get(b"Name").is_none() {
                        out.add(
                            Rule::Layers,
                            "an optional content configuration has no Name",
                        );
                    }
                    if d.get(b"AS").is_some() {
                        out.add(
                            Rule::Layers,
                            "an optional content configuration has an AS entry",
                        );
                    }
                }
            }
        }
    }
    output_intent(t, catalog, out);
}

/// The PDF/X output intent, and its profile.
fn output_intent(t: &Table, catalog: Option<&Dict>, out: &mut Problems) {
    let intents = catalog
        .and_then(|c| c.get(b"OutputIntents"))
        .and_then(|o| t.resolve(o));
    let pdfx = match intents {
        Some(Object::Array(a)) => a
            .iter()
            .filter_map(|i| t.dict(i))
            .find(|d| d.get(b"S").and_then(Object::as_name) == Some(b"GTS_PDFX")),
        _ => None,
    };
    let Some(oi) = pdfx else {
        out.add(Rule::OutputIntent, "no PDF/X output intent (GTS_PDFX)");
        return;
    };
    if oi.get(b"OutputConditionIdentifier").is_none() {
        out.add(
            Rule::OutputIntent,
            "the output intent has no OutputConditionIdentifier",
        );
    }
    if oi.get(b"DestOutputProfile").is_none() && oi.get(b"DestOutputProfileRef").is_none() {
        // A registered condition may go without its profile in X-1a only;
        // X-4 embeds it (X-4p references it).
        out.add(
            Rule::OutputIntent,
            "the output intent has no profile (DestOutputProfile)",
        );
    }
}

/// The XMP packet of metadata stream `n`, as text.
fn xmp_text(t: &Table, n: u32) -> Option<String> {
    let Some(Entry::Stream { dict, data }) = t.get(n) else {
        return None;
    };
    let d = retex_pdf_reader::filter::decode(dict, data).ok()?;
    Some(String::from_utf8_lossy(&d).into_owned())
}

/// The page boxes and annotations.
fn pages(t: &Table, out: &mut Problems) {
    for (_, page) in t.pages() {
        let get = |k: &[u8]| {
            page.get(k)
                .and_then(|b| t.resolve(b))
                .and_then(crate::press::rect)
        };
        let Some(media) = get(b"MediaBox") else {
            out.add(Rule::PageBoxes, "a page has no MediaBox");
            continue;
        };
        let trim = get(b"TrimBox").or_else(|| get(b"ArtBox"));
        let Some(trim) = trim else {
            out.add(
                Rule::PageBoxes,
                "a page has neither a TrimBox nor an ArtBox",
            );
            continue;
        };
        let inside = |a: [f64; 4], b: [f64; 4]| {
            a[0] >= b[0] - 0.01 && a[1] >= b[1] - 0.01 && a[2] <= b[2] + 0.01 && a[3] <= b[3] + 0.01
        };
        let bleed = get(b"BleedBox");
        if !inside(trim, bleed.unwrap_or(media))
            || bleed.is_some_and(|b| !inside(b, media))
            || !inside(trim, media)
        {
            out.add(
                Rule::PageBoxes,
                "the page boxes do not nest (TrimBox in BleedBox in MediaBox)",
            );
        }
        if let Some(Object::Array(annots)) = page.get(b"Annots").and_then(|a| t.resolve(a)) {
            for a in annots {
                let Some(d) = t.dict(a) else { continue };
                let sub = d.get(b"Subtype").and_then(Object::as_name);
                if matches!(sub, Some(b"PrinterMark" | b"TrapNet")) {
                    continue;
                }
                let r = d
                    .get(b"Rect")
                    .and_then(|r| t.resolve(r))
                    .and_then(crate::press::rect);
                let area = bleed.unwrap_or(trim);
                let overlaps = r.is_none_or(|r| {
                    r[0] < area[2] && r[2] > area[0] && r[1] < area[3] && r[3] > area[1]
                });
                if overlaps {
                    out.add(
                        Rule::Interactive,
                        match sub {
                            Some(b"Widget") => "a form field on a page",
                            Some(b"Link") => "a link on a page",
                            _ => "an annotation on a page",
                        },
                    );
                }
            }
        }
        if page.get(b"AA").is_some() {
            out.add(Rule::Interactive, "actions (AA) on a page");
        }
    }
}

/// What the objects use: fonts, colour spaces, transparency, images,
/// interactive content.
fn resources(t: &Table, variant: Variant, out: &mut Problems) {
    let x1a = variant == Variant::X1a;
    let catalog = t.get(t.root).and_then(Entry::dict);
    if let Some(c) = catalog {
        if c.get(b"AcroForm").is_some() {
            out.add(Rule::Interactive, "an interactive form (AcroForm)");
        }
        if let Some(a) = c.get(b"OpenAction").and_then(|a| t.dict(a))
            && a.get(b"S").and_then(Object::as_name) == Some(b"JavaScript")
        {
            out.add(Rule::Interactive, "JavaScript");
        }
        if let Some(names) = c.get(b"Names").and_then(|n| t.dict(n))
            && names.get(b"JavaScript").is_some()
        {
            out.add(Rule::Interactive, "JavaScript");
        }
        if c.get(b"AA").is_some() {
            out.add(Rule::Interactive, "actions (AA) on the document");
        }
    }
    let mut rgb_ok = false;
    // PDF/X-4: device RGB is allowed under a default colour space or an
    // RGB output intent; ICC-based RGB always.
    for (_, page) in t.pages() {
        let res = page.get(b"Resources").and_then(|r| t.dict(r));
        let cs = res
            .and_then(|r| r.get(b"ColorSpace"))
            .and_then(|c| t.dict(c));
        if cs.is_some_and(|c| c.get(b"DefaultRGB").is_some()) {
            rgb_ok = true;
        }
    }
    for e in t.objects.iter().flatten() {
        let (d, is_stream) = match e {
            Entry::Plain(Object::Dict(d)) => (d, false),
            Entry::Stream { dict, .. } => (dict, true),
            _ => continue,
        };
        let ty = d.get(b"Type").and_then(Object::as_name);
        let sub = d.get(b"Subtype").and_then(Object::as_name);
        // Fonts embedded.
        if ty == Some(b"FontDescriptor")
            && !["FontFile", "FontFile2", "FontFile3"]
                .iter()
                .any(|k| d.get(k.as_bytes()).is_some())
        {
            out.add(Rule::Fonts, "a font is not embedded");
        }
        // Graphics states.
        if ty == Some(b"ExtGState") || d.get(b"SMask").is_some() && !is_stream {
            if d.get(b"TR")
                .is_some_and(|v| v.as_name() != Some(b"Identity"))
                || d.get(b"TR2")
                    .is_some_and(|v| v.as_name() != Some(b"Default"))
            {
                out.add(Rule::DeviceDependent, "a transfer function");
            }
            if x1a {
                let below = |k: &[u8]| d.get(k).and_then(Object::as_f64).is_some_and(|a| a < 1.0);
                if below(b"CA") || below(b"ca") {
                    out.add(Rule::Transparency, "transparency: an opacity below 1");
                }
                if d.get(b"SMask")
                    .is_some_and(|m| m.as_name() != Some(b"None"))
                {
                    out.add(Rule::Transparency, "transparency: a soft mask");
                }
                if d.get(b"BM")
                    .is_some_and(|m| !matches!(m.as_name(), Some(b"Normal" | b"Compatible")))
                {
                    out.add(Rule::Transparency, "transparency: a blend mode");
                }
            }
        }
        if is_stream && sub == Some(b"PS") {
            out.add(Rule::DeviceDependent, "a PostScript XObject");
        }
        if is_stream && sub == Some(b"Image") {
            let filters = match d.get(b"Filter") {
                Some(Object::Name(n)) => vec![n.clone()],
                Some(Object::Array(a)) => a
                    .iter()
                    .filter_map(|f| f.as_name().map(<[u8]>::to_vec))
                    .collect(),
                _ => Vec::new(),
            };
            if x1a {
                if filters.iter().any(|f| f == b"JPXDecode") {
                    out.add(
                        Rule::Images,
                        "a JPEG 2000 image, which PDF/X-1a does not allow",
                    );
                }
                if d.get(b"SMask").is_some()
                    || d.get(b"SMaskInData").and_then(Object::as_i64).unwrap_or(0) > 0
                {
                    out.add(
                        Rule::Transparency,
                        "transparency: an image with a soft mask",
                    );
                }
                if d.get(b"BitsPerComponent").and_then(Object::as_i64) == Some(16) {
                    out.add(
                        Rule::Images,
                        "a 16-bit image, which PDF/X-1a (PDF 1.3) does not allow",
                    );
                }
            }
            if filters.iter().any(|f| f == b"LZWDecode") && x1a {
                out.add(Rule::Images, "LZW compression");
            }
        }
        if (is_stream && sub == Some(b"Form") || ty == Some(b"Page"))
            && x1a
            && let Some(g) = d.get(b"Group").and_then(|g| t.dict(g))
            && g.get(b"S").and_then(Object::as_name) == Some(b"Transparency")
        {
            out.add(Rule::Transparency, "transparency: a transparency group");
        }
        // Embedded files are allowed; references to files outside are
        // not.
        if ty == Some(b"Filespec") && d.get(b"EF").is_none() {
            out.add(Rule::Interactive, "a reference to an external file");
        }
        if d.get(b"S").and_then(Object::as_name) == Some(b"JavaScript") {
            out.add(Rule::Interactive, "JavaScript");
        }
    }
    // Colour spaces anywhere in the file.
    let mut spaces = Spaces::default();
    let contents = crate::cmyk::content_streams(t);
    for (n, e) in t.objects.iter().enumerate() {
        match e {
            Some(Entry::Plain(o)) => spaces.walk(o, 0),
            Some(Entry::Stream { dict, data }) => {
                spaces.walk(&Object::Dict(dict.clone()), 0);
                // Content: pages', forms', patterns'.
                if contents.contains_key(&(n as u32))
                    && let Ok(c) = retex_pdf_reader::filter::decode(dict, data)
                {
                    spaces.content(&c);
                }
            }
            None => {}
        }
    }
    if x1a {
        if spaces.rgb {
            out.add(Rule::Colour, "RGB colour, which PDF/X-1a does not allow");
        }
        if spaces.calibrated {
            out.add(
                Rule::Colour,
                "ICC-based, calibrated or Lab colour, which PDF/X-1a does not allow",
            );
        }
    } else if spaces.device_rgb && !rgb_ok {
        out.add(
            Rule::Colour,
            "device RGB colour without an ICC profile (DefaultRGB)",
        );
    }
}

/// The colour spaces used.
#[derive(Default)]
struct Spaces {
    /// RGB of any kind.
    rgb: bool,
    /// Device RGB.
    device_rgb: bool,
    /// ICC-based, calibrated, Lab.
    calibrated: bool,
}

impl Spaces {
    fn walk(&mut self, o: &Object, depth: usize) {
        if depth > 16 {
            return;
        }
        match o {
            Object::Name(n) => match n.as_slice() {
                b"DeviceRGB" => {
                    self.rgb = true;
                    self.device_rgb = true;
                }
                b"CalRGB" | b"CalGray" | b"Lab" | b"ICCBased" => self.calibrated = true,
                _ => {}
            },
            Object::Array(a) => {
                if let Some(b"ICCBased") = a.first().and_then(Object::as_name) {
                    self.calibrated = true;
                    return;
                }
                a.iter().for_each(|v| self.walk(v, depth + 1));
            }
            Object::Dict(d) => {
                for (k, v) in &d.0 {
                    // Not colour: an output intent's profile, a font.
                    if matches!(
                        k.as_slice(),
                        b"DestOutputProfile" | b"OutputIntents" | b"Metadata"
                    ) {
                        continue;
                    }
                    if k == b"Alternate" {
                        continue;
                    }
                    self.walk(v, depth + 1);
                }
            }
            _ => {}
        }
    }

    /// The colour operators of content stream `c`.
    fn content(&mut self, c: &[u8]) {
        for t in crate::content::parse(c) {
            if let crate::content::Token::Op(op) = t
                && (op == b"rg" || op == b"RG")
            {
                self.rgb = true;
                self.device_rgb = true;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A one-page PDF drawing `content`, with page entries `page`.
    fn pdf(content: &str, page: &str) -> Vec<u8> {
        let objects = [
            "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_owned(),
            format!(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Contents 4 0 R {page} >>"
            ),
            format!(
                "<< /Length {} >>\nstream\n{content}\nendstream",
                content.len() + 1
            ),
        ];
        let mut out = b"%PDF-1.4\n".to_vec();
        let mut offsets = Vec::new();
        for (i, o) in objects.iter().enumerate() {
            offsets.push(out.len());
            out.extend(format!("{} 0 obj\n{o}\nendobj\n", i + 1).into_bytes());
        }
        let xref = out.len();
        out.extend(format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).into_bytes());
        for o in offsets {
            out.extend(format!("{o:010} 00000 n \n").into_bytes());
        }
        out.extend(
            format!(
                "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
                objects.len() + 1
            )
            .into_bytes(),
        );
        out
    }

    #[test]
    fn a_plain_pdf_is_not_a_pdf_x() {
        let p = problems(&pdf("1 0 0 rg 0 0 10 10 re f", ""), Variant::X1a).unwrap();
        for want in [
            "no PDF/X output intent (GTS_PDFX)",
            "no PDF/X version (GTS_PDFXVersion) in the Info dictionary",
            "a page has neither a TrimBox nor an ArtBox",
            "RGB colour, which PDF/X-1a does not allow",
            "the file has no /ID in its trailer",
        ] {
            assert!(p.iter().any(|s| s == want), "{want}: {p:?}");
        }
        let p = problems(&pdf("0 g", "/TrimBox [0 0 250 200]"), Variant::X4).unwrap();
        assert!(p.iter().any(|s| s == "no XMP metadata"), "{p:?}");
        assert!(p.iter().any(|s| s.contains("do not nest")), "{p:?}");
    }
}
