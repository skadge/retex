//! Fuzz targets: each takes one input and runs it through a parser and the
//! code that processes what was parsed. Errors are fine; panics, aborts and
//! hangs are what the fuzzer looks for.

use std::collections::BTreeSet;

use retex_font::font::OpenTypeFont;
use retex_font::request::FontRequest;
use retex_font::shape::Shaper;
use retex_font::texfont::TexFont;

/// A fuzz target.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    /// OpenType and TrueType fonts: tables, outlines, TeX metrics, shaping,
    /// subsetting.
    Otf,
    /// TFM metric files.
    Tfm,
    /// Virtual fonts.
    Vf,
    /// Type 1 fonts (`.pfb`/`.pfa`) and their subsetting.
    Type1,
    /// PNG images: probing, copying, decoding.
    Png,
    /// JPEG images.
    Jpeg,
    /// PDF files: parsing, pages, import into a PDF.
    Pdf,
    /// Hyphenation patterns and exceptions, and serialized languages.
    Hyph,
    /// Font map files, encodings and font requests (text).
    Text,
}

/// All targets.
pub const ALL: &[Target] = &[
    Target::Otf,
    Target::Tfm,
    Target::Vf,
    Target::Type1,
    Target::Png,
    Target::Jpeg,
    Target::Pdf,
    Target::Hyph,
    Target::Text,
];

impl Target {
    /// The target's name on the command line.
    pub fn name(self) -> &'static str {
        match self {
            Target::Otf => "otf",
            Target::Tfm => "tfm",
            Target::Vf => "vf",
            Target::Type1 => "type1",
            Target::Png => "png",
            Target::Jpeg => "jpeg",
            Target::Pdf => "pdf",
            Target::Hyph => "hyph",
            Target::Text => "text",
        }
    }

    /// The target named `s`.
    pub fn from_name(s: &str) -> Option<Target> {
        ALL.iter().copied().find(|t| t.name() == s)
    }

    /// Runs one input.
    pub fn run(self, data: &[u8]) {
        match self {
            Target::Otf => otf(data),
            Target::Tfm => {
                let _ = retex_font::tfm::Tfm::parse(data);
            }
            Target::Vf => {
                let _ = retex_font::vf::Vf::parse(data);
            }
            Target::Type1 => type1(data),
            Target::Png => {
                let _ = retex_image::png::probe(data);
                let _ = retex_image::png::embed(data);
                let _ = retex_image::png::decode(data);
            }
            Target::Jpeg => {
                let _ = retex_image::jpeg::header(data);
                let _ = retex_image::jpeg::probe(data);
            }
            Target::Pdf => pdf(data),
            Target::Hyph => hyph(data),
            Target::Text => text(data),
        }
    }
}

fn otf(data: &[u8]) {
    let Ok(font) = OpenTypeFont::parse(data, 0) else {
        return;
    };
    let _ = font.glyph_bboxes();
    let few: BTreeSet<u16> = (0..font.num_glyphs.min(48)).collect();
    if let Some(cff) = &font.cff {
        let gids: Vec<u16> = few.iter().copied().collect();
        let _ = retex_font::cff::subset::subset_cid(cff, "Fuzz-Regular", &gids);
    }
    let _ = retex_font::glyf_subset::subset_glyf(data, 0, &few);
    if let Some(math) = &font.math {
        for g in 0..font.num_glyphs.min(64) {
            let _ = (math.italic(g), math.top_accent(g));
            let _ = (math.vertical(g), math.horizontal(g));
        }
        let _ = math.constant("AxisHeight");
    }
    for (script, lang, feature) in [("latn", "dflt", "liga"), ("arab", "ARA ", "init")] {
        let _ = font.provides_feature(script, lang, feature);
    }
    let _ = font.glyph_by_name("f_i");
    let _ = font.postscript_name();
    // Shaping in several scripts: the request names the script, and the
    // text has Latin ligatures and kerning pairs, Arabic joining, Indic
    // reordering, Hebrew marks and math characters.
    for raw in [
        "file:fuzz.otf",
        "file:fuzz.otf:mode=node;+liga;+kern;+smcp;script=latn",
        "file:fuzz.otf:mode=node;script=arab;+init;+medi;+fina;+rlig;+calt;+mark",
        "file:fuzz.otf:mode=node;script=deva;language=HIN;+abvs;+blws;+pres",
        "file:fuzz.otf:mode=base;script=math;+ssty=1;+dtls",
    ] {
        let Ok(req) = FontRequest::parse(raw) else {
            continue;
        };
        for size in [10 * 65536, 655, 100 * 65536] {
            if let Ok(tex) = TexFont::new(&font, &req, "fuzz.otf".into(), size) {
                let shaper = Shaper::new(&font, &req);
                let text: Vec<u32> = "fi ffl Wave AVATAR “quotes” x²̃ ᾅ ﬀ لا سلام नमस्ते क्षि שָׁלוֹם ∑√𝑥"
                    .chars()
                    .map(u32::from)
                    .collect();
                let _ = shaper.shape(&font, &tex, &text);
                let _ = tex.to_bytes();
            }
        }
    }
}

fn type1(data: &[u8]) {
    let Some(t) = retex_pdf::type1::Type1::parse(data) else {
        return;
    };
    let keep: BTreeSet<String> = [".notdef", "a", "b", "fi", "space", "Aacute"]
        .iter()
        .map(|s| (*s).to_owned())
        .collect();
    let keep = t.with_seac_components(&keep);
    let _ = t.subset(&keep, "ABCDEF+Fuzz");
}

fn pdf(data: &[u8]) {
    use retex_pdf::import::{ImportOptions, PdfImport};
    use retex_pdf::writer::{PdfWriter, WriterOptions};
    let Ok(file) = retex_image::pdf::PdfFile::parse(data) else {
        return;
    };
    let pages = file.page_count().min(3);
    for p in 1..=pages {
        let _ = file.page_box(p, retex_image::PageBox::Crop);
        let Ok(mut w) = PdfWriter::new(Vec::new(), WriterOptions::default()) else {
            return;
        };
        let form = w.alloc();
        let _ = PdfImport::new().write_page(&mut w, &file, p, &ImportOptions::default(), form);
    }
    let _ = retex_image::probe(data, 1, retex_image::PageBox::Crop);
}

fn hyph(data: &[u8]) {
    let _ = retex_hyph::Language::from_bytes(data);
    let text = String::from_utf8_lossy(data);
    let mut lang = retex_hyph::Language::new();
    lang.add_patterns(&text);
    let _ = lang.add_exceptions(&text);
    for w in [
        "hyphenation",
        "x",
        "",
        "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
    ] {
        let word: Vec<u32> = w.chars().map(u32::from).collect();
        let _ = lang.hyphenate(&word, 2, 3);
    }
}

fn text(data: &[u8]) {
    let text = String::from_utf8_lossy(data);
    let _ = retex_pdf::type1::FontMap::parse(&text);
    let _ = retex_pdf::type1::parse_encoding(&text);
    for line in text.lines() {
        let _ = retex_pdf::type1::parse_map_line(line);
        let _ = FontRequest::parse(line);
    }
}
