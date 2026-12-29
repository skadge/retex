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
    /// SVG images converted to PDF, the result read back and converted to
    /// SVG again.
    Svg,
    /// GIF, WebP, TIFF, JBIG2 and JPEG 2000 images.
    Images,
    /// PDF files through the output converters: SVG, HTML and ODF
    /// documents, PDF/X.
    PdfOut,
    /// BibTeX runs (`.aux`, `.bst` and `.bib` files) and biber's `.bib`
    /// parser.
    Bibtex,
    /// `.bib` files through the lossless reader of editors: the items
    /// cover the text on character boundaries; names and LaTeX of the
    /// values decoded.
    BibSyntax,
    /// makeindex runs (`.idx` and `.ist` files).
    Makeindex,
    /// MetaPost programs, in the three number systems.
    Mp,
    /// Source code through every lexer of the highlighter (minted).
    Highlight,
    /// TeX files through the language server's scanner and hints.
    Lsp,
    /// LPeg patterns built and matched by Lua programs.
    Lpeg,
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
    Target::Svg,
    Target::Images,
    Target::PdfOut,
    Target::Bibtex,
    Target::BibSyntax,
    Target::Makeindex,
    Target::Mp,
    Target::Highlight,
    Target::Lsp,
    Target::Lpeg,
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
            Target::Svg => "svg",
            Target::Images => "images",
            Target::PdfOut => "pdfout",
            Target::Bibtex => "bibtex",
            Target::BibSyntax => "bibsyntax",
            Target::Makeindex => "makeindex",
            Target::Mp => "mp",
            Target::Highlight => "highlight",
            Target::Lsp => "lsp",
            Target::Lpeg => "lpeg",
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
            Target::Svg => svg(data),
            Target::Images => images(data),
            Target::PdfOut => pdf_out(data),
            Target::Bibtex => bibtex(data),
            Target::BibSyntax => bib_syntax(data),
            Target::Makeindex => makeindex(data),
            Target::Mp => mp(data),
            Target::Highlight => highlight(data),
            Target::Lsp => lsp(data),
            Target::Lpeg => {
                let out = lpeg_cases(&String::from_utf8_lossy(data));
                if std::env::var_os("RETEX_FUZZ_SHOW").is_some() {
                    eprintln!("{out}");
                }
            }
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
                for g in 0..font.num_glyphs {
                    std::hint::black_box(tex.glyph_metrics(g));
                }
            }
        }
    }
}

fn type1(data: &[u8]) {
    let Some(t) = retex_font::type1::Type1::parse(data) else {
        return;
    };
    let keep: BTreeSet<String> = [".notdef", "a", "b", "fi", "space", "Aacute"]
        .iter()
        .map(|s| (*s).to_owned())
        .collect();
    let keep = t.with_seac_components(&keep);
    let _ = t.subset(&keep, "ABCDEF+Fuzz");
    let (glyphs, subrs) = t.charstrings();
    for cs in glyphs.values() {
        std::hint::black_box(retex_svg::outline::type1_outline(cs, &subrs, &glyphs));
    }
}

fn pdf(data: &[u8]) {
    use retex_pdf::import::{ImportOptions, PdfImport};
    use retex_pdf::writer::{PdfWriter, WriterOptions};
    let Ok(file) = retex_pdf_reader::PdfFile::parse(data) else {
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
    let _ = retex_font::fontmap::FontMap::parse(&text);
    let _ = retex_font::fontmap::parse_encoding(&text);
    for line in text.lines() {
        let _ = retex_font::fontmap::parse_map_line(line);
        let _ = FontRequest::parse(line);
    }
}

/// The parts of an input made of several files, separated by NUL bytes.
pub const SEPARATOR: u8 = 0;

fn parts(data: &[u8], n: usize) -> Vec<&[u8]> {
    let mut v: Vec<&[u8]> = data.splitn(n, |&b| b == SEPARATOR).collect();
    v.resize(n, b"");
    v
}

/// The directory where the `svg` target writes its input as `fuzz.svg`,
/// so that the file can refer to itself and its neighbours.
fn svg_dir() -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("retex-fuzz-svg-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);
    dir
}

fn svg(data: &[u8]) {
    use std::sync::{Arc, OnceLock};
    static FONTS: OnceLock<Vec<std::path::PathBuf>> = OnceLock::new();
    thread_local!(static INIT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) });
    if !INIT.get() {
        INIT.set(true);
        let fonts = FONTS
            .get_or_init(|| {
                ["DejaVuSans.ttf", "DejaVuSerif.ttf", "lmroman10-regular.otf"]
                    .iter()
                    .filter_map(|n| crate::kpsewhich(n))
                    .collect()
            })
            .clone();
        // Any family: the same few fonts (none for some names).
        retex_image::svg::set_font_finder(Arc::new(move |name: &str| {
            if name.starts_with('N') {
                Vec::new()
            } else {
                fonts.clone()
            }
        }));
    }
    let _ = retex_image::svg::is_svg(data);
    let dir = svg_dir();
    let _ = std::fs::write(dir.join("fuzz.svg"), data);
    let Ok(conv) = retex_image::svg::to_pdf(data, Some(&dir)) else {
        return;
    };
    // The PDF written must read back as one page.
    let file = match retex_pdf_reader::PdfFile::parse(&conv.pdf) {
        Ok(f) => f,
        Err(e) => panic!("the PDF made from the SVG file does not parse: {e}"),
    };
    assert_eq!(
        file.page_count(),
        1,
        "the PDF made from the SVG file has one page"
    );
    assert!(
        file.page_box(1, retex_image::PageBox::Crop).is_some(),
        "the PDF made from the SVG file has a page box"
    );
    let _ = retex_image::probe(data, 1, retex_image::PageBox::Crop);
    let _ = retex_svg::convert(&file);
}

fn images(data: &[u8]) {
    use retex_image::{Kind, PageBox};
    let _ = retex_image::probe(data, 1, PageBox::Crop);
    match retex_image::kind_of(data) {
        Some(k @ (Kind::Gif | Kind::Webp | Kind::Tiff)) => {
            let _ = retex_image::raster::probe(k, data);
            let _ = retex_image::raster::decode(k, data);
            let _ = retex_image::raster::is_lossy_webp(data);
        }
        Some(Kind::Jxl) => {
            let _ = retex_image::jxl::probe(data);
            let _ = retex_image::jxl::decode(data);
            let _ = retex_image::jxl::is_lossy(data);
            let _ = retex_image::jxl::reconstructed_jpeg(data);
        }
        Some(Kind::Jbig2) => {
            let _ = retex_image::jbig2::segments(data);
            for page in [1, 2, 0] {
                let _ = retex_image::jbig2::probe(data, page);
                let _ = retex_image::jbig2::embed(data, page);
            }
        }
        Some(Kind::Jpx) => {
            let _ = retex_image::jpx::probe(data);
        }
        _ => {}
    }
}

/// The ICC profiles of PDF/X: TeX Live's, when installed.
fn profiles() -> Option<&'static (Vec<u8>, Vec<u8>)> {
    static P: std::sync::OnceLock<Option<(Vec<u8>, Vec<u8>)>> = std::sync::OnceLock::new();
    P.get_or_init(|| {
        let read = |n: &str| crate::kpsewhich(n).and_then(|p| std::fs::read(p).ok());
        Some((read("FOGRA39L_coated.icc")?, read("sRGB.icc")?))
    })
    .as_ref()
}

fn pdf_out(data: &[u8]) {
    let Ok(file) = retex_pdf_reader::PdfFile::parse(data) else {
        return;
    };
    let _ = retex_svg::convert(&file);
    // The pages as PDF/X flattening renders them, for reproducing a
    // renderer's failure outside retex.
    if let Some(dir) = std::env::var_os("RETEX_FUZZ_SVG_OUT") {
        for n in 1..=file.page_count().min(8) {
            if let Some((page, _)) = retex_svg::convert_page(&file, n) {
                let path = std::path::Path::new(&dir).join(format!("page{n}.svg"));
                let _ = std::fs::write(&path, &page.svg);
                eprintln!("{}: {} x {} pt", path.display(), page.width, page.height);
            }
        }
    }
    struct Hooks;
    impl retex_svg::Hooks for Hooks {}
    let none = |_: &str| None;
    let opts = retex_odf::Options {
        find_font: &|_| None,
        read_file: &none,
        slide_per_page: data.len() % 12 >= 6,
        editable_formulas: data.len() % 4 < 2,
    };
    // One more converter per input (each one interprets every page).
    match data.len() % 7 {
        0 => drop(retex_svg::convert_pages(&file, &mut Hooks)),
        1 => drop(retex_odf::html(&file, &opts)),
        2 => drop(retex_odf::markdown(
            &file,
            &opts,
            "media",
            retex_odf::PageReferences::Replace,
        )),
        3 => drop(retex_odf::odt(&file, &opts)),
        4 => drop(retex_odf::odp(&file, &opts)),
        6 => drop(retex_odf::epub(&file, &opts, &Default::default(), "job")),
        _ => {}
    }
    if data.len() % 7 == 5
        && let Some((cmyk, rgb)) = profiles()
    {
        // X-1a flattens transparency at a low resolution (the default
        // 400 dpi takes too long and too much memory for fuzzing).
        let variant = if (data.len() / 6).is_multiple_of(2) {
            retex_pdfx::Variant::X4
        } else {
            retex_pdfx::Variant::X1a
        };
        let opts = retex_pdfx::Options {
            variant,
            title: "fuzz".into(),
            output_profile: cmyk.clone(),
            output_condition: "FOGRA39L Coated".into(),
            output_condition_id: "FOGRA39".into(),
            rgb_profile: rgb.clone(),
            dpi: 9.0,
            gwg: !data.len().is_multiple_of(3),
            bleed: if data.len().is_multiple_of(5) {
                9.0
            } else {
                0.0
            },
            crop_marks: data.len().is_multiple_of(7),
            black_overprint: true,
        };
        if let Ok(out) = retex_pdfx::conform(data, &opts)
            && let Err(e) = retex_pdf_reader::PdfFile::parse(&out.pdf)
        {
            panic!("the PDF/X file does not parse: {e}");
        }
    }
}

fn bibtex(data: &[u8]) {
    let p = parts(data, 3);
    let mut files = retex_bib::MemFiles::new();
    files.insert("fuzz.aux", p[0]);
    files.insert("fuzz.bst", p[1]);
    files.insert("fuzz.bib", p[2]);
    let _ = retex_bib::bibtex::run("fuzz", &files, &retex_bib::bibtex::Options::default());
    let _ = retex_bib::entries(&String::from_utf8_lossy(p[2]));
}

/// The lossless reader: a panic when its items do not cover the text,
/// or a span is not on character boundaries.
fn bib_syntax(data: &[u8]) {
    use retex_bib::syntax::{self, Item};
    let text = String::from_utf8_lossy(data);
    let file = syntax::parse(&text);
    let mut at = 0;
    let spans = |item: &Item| -> Vec<syntax::Span> {
        let mut v = vec![item.span()];
        if let Item::Entry(e) = item {
            v.push(e.ty.span);
            v.extend(e.key.iter().map(|k| k.span));
            for f in &e.fields {
                v.extend([f.span, f.name.span, f.value.span]);
                v.extend(f.value.pieces.iter().flat_map(|p| [p.span, p.content]));
            }
            if let Some(err) = &e.error {
                v.push(syntax::Span {
                    start: err.offset,
                    end: err.offset,
                });
            }
        }
        v
    };
    for item in &file.items {
        let s = item.span();
        assert_eq!(s.start, at, "gap or overlap before {item:?}");
        assert!(s.end > s.start, "empty item {item:?}");
        at = s.end;
        for sp in spans(item) {
            assert!(
                sp.start <= sp.end && item.span().start <= sp.start && sp.end <= item.span().end
            );
            assert!(
                text.is_char_boundary(sp.start) && text.is_char_boundary(sp.end),
                "{sp:?}"
            );
            let _ = file.position(&text, sp.start);
        }
        if let Item::Entry(e) = item {
            let _ = retex_bib::types::entry_type(&e.ty_lower, retex_bib::types::Dialect::Biblatex)
                .map(|t| t.missing(|f| e.field(f).is_some()));
            for f in &e.fields {
                let d = retex_bib::latex::decode(&f.value.text);
                let _ = retex_bib::names::parse_list(&d);
                let _ = retex_bib::latex::fold_key(&f.value.text);
            }
        }
    }
    assert_eq!(at, text.len(), "items end before the text");
}

fn makeindex(data: &[u8]) {
    let p = parts(data, 2);
    let mut files = retex_index::MemFiles::new();
    files.insert("fuzz.idx", p[0]);
    files.insert("fuzz.ist", p[1]);
    for (style, flags) in [(None, 0u8), (Some("fuzz.ist".to_owned()), 1), (None, 2)] {
        let opts = retex_index::Options {
            inputs: vec!["fuzz.idx".into()],
            style,
            compress_blanks: flags == 1,
            german: flags == 2,
            letter_ordering: flags == 2,
            no_ranges: flags == 1,
            quiet: true,
            ..retex_index::Options::default()
        };
        let _ = retex_index::run(&files, &opts);
    }
}

/// MetaPost's files for the `mp` target: plain.mp and a font's metrics
/// (for `infont`), nothing else; files written are dropped.
struct MpHost;

impl retex_mp::files::Host for MpHost {
    fn find_file(&mut self, name: &str, mode: &str, _ftype: i32) -> Option<String> {
        if !mode.starts_with('r') {
            return Some(name.to_owned());
        }
        let base = name.trim_end_matches(".mp");
        match base {
            "plain" | "cmr10.tfm" | "cmr10" => crate::kpsewhich(if base == "plain" {
                "plain.mp"
            } else {
                "cmr10.tfm"
            })
            .map(|p| p.to_string_lossy().into_owned()),
            _ => None,
        }
    }

    fn write_file(&mut self, _path: &str, _data: &[u8]) {}

    fn run_script(&mut self, _mp: &retex_mp::Mp, _code: &[u8]) -> Option<Vec<u8>> {
        None
    }
}

fn mp(data: &[u8]) {
    use retex_mp::number::Mode;
    let mode = match data.len() % 3 {
        0 => Mode::Scaled,
        1 => Mode::Double,
        _ => Mode::Decimal,
    };
    let mut mp = retex_mp::Mp::initialize(retex_mp::Options {
        mode,
        random_seed: 1,
        interaction: 1,
        date: Some((2026, 1, 1, 0)),
        host: Box::new(MpHost),
        ..retex_mp::Options::default()
    });
    // mplib reads a chunk as one line: lines joined, comments cut.
    let mut code = Vec::with_capacity(data.len());
    for line in data.split(|&b| b == b'\n') {
        let cut = line.iter().position(|&b| b == b'%').unwrap_or(line.len());
        code.extend_from_slice(&line[..cut]);
        code.push(b' ');
    }
    let r = mp.execute(&code);
    let f = mp.finish();
    // For looking at what the generator's programs do.
    if std::env::var_os("RETEX_FUZZ_SHOW").is_some() {
        eprintln!("{}", String::from_utf8_lossy(&r.log));
        eprintln!("{}", String::from_utf8_lossy(&f.log));
    }
    // A confusion is MetaPost's own crash: worth a look (does mpost crash
    // there too?).
    // (after an error, a confusion reads "I can't go on meeting you").
    let log = String::from_utf8_lossy(&r.log);
    let confusion = log
        .find("This can't happen (")
        .map(|i| log[i..log[i..].find(')').map_or(log.len(), |j| i + j + 1)].to_owned())
        .or_else(|| {
            log.contains("I can't go on meeting you like this")
                .then(|| {
                    "confusion after an error (I can't go on meeting you like this)".to_owned()
                })
        });
    // A finding only where mpost gets through (it crashes, or has its own
    // confusion, on most such inputs).
    if let Some(c) = confusion
        && !mpost_fails(&code, mode)
    {
        panic!("{c}, where mpost does not");
    }
}

fn highlight(data: &[u8]) {
    let code = String::from_utf8_lossy(data);
    for lexer in [
        "bash",
        "c",
        "go",
        "java",
        "javascript",
        "json",
        "julia",
        "markdown",
        "matlab",
        "python",
        "r",
        "rust",
        "latex",
        "text",
        "typescript",
        "xml",
        "yaml",
    ] {
        let _ = retex_highlight::tokens(lexer, &code);
    }
    // Options of minted, from the input's length.
    let mut opts = retex_highlight::Options {
        lexer: ["python", "rust", "latex", "c"][data.len() % 4].to_owned(),
        ..retex_highlight::Options::default()
    };
    for (k, v) in [
        ("gobble", "3"),
        ("autogobble", "true"),
        ("mathescape", "true"),
        ("texcomments", "true"),
        ("escapeinside", "||"),
        ("codetagify", "TODO,XXX"),
        ("keywordcase", "upper"),
        ("stripall", "true"),
    ]
    .iter()
    .take(data.len() % 9)
    {
        let _ = opts.set(k, v);
    }
    let _ = retex_highlight::highlight(&code, &opts);
}

fn lsp(data: &[u8]) {
    let text = String::from_utf8_lossy(data);
    let _ = retex_lsp::scan::places(&text);
    let _ = retex_lsp::lint::local_packages(&text);
    let verbatim = retex_lsp::lint::verbatim_environments(&text);
    let _ = retex_lsp::lint::included_files(&text);
    let _ = retex_lsp::lint::file_hints("fuzz.tex", &text, true, &verbatim);
}

/// The differential driver of retex-lpeg's tests.
pub fn lpeg_driver() -> &'static str {
    static D: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    D.get_or_init(|| {
        let p = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../retex-lpeg/tests/lpeg/driver.lua");
        std::fs::read_to_string(p).unwrap_or_default()
    })
}

/// Runs the case file `src` with retex's lpeg: the driver's output (one
/// line per case), or the error that stopped it.
pub fn lpeg_cases(src: &str) -> String {
    let lua = mlua::Lua::new();
    if retex_lpeg::install(&lua).is_err() {
        return String::new();
    }
    // Endless Lua loops are the program's, not LPeg's: a budget of
    // instructions.
    let _ = lua.set_hook(
        mlua::HookTriggers::new().every_nth_instruction(1 << 24),
        |_, _| Err(mlua::Error::runtime("instruction budget")),
    );
    match lua
        .load(lpeg_driver())
        .set_name("=driver")
        .call::<String>((src, true))
    {
        Ok(s) => s,
        Err(e) => format!("driver error: {e}"),
    }
}

/// Whether mpost -ini (MetaPost 2.11, if installed) crashes or stops with
/// a confusion on `code` in number system `mode`.
fn mpost_fails(code: &[u8], mode: retex_mp::number::Mode) -> bool {
    use retex_mp::number::Mode;
    let dir = std::env::temp_dir().join(format!("retex-fuzz-mpost-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);
    let mut file = b"batchmode;".to_vec();
    file.extend_from_slice(code);
    file.extend_from_slice(b"\nend.\n");
    if std::fs::write(dir.join("f.mp"), &file).is_err() {
        return true;
    }
    let ns = match mode {
        Mode::Scaled => "scaled",
        Mode::Double => "double",
        Mode::Decimal => "decimal",
    };
    let Ok(status) = std::process::Command::new("timeout")
        .args(["20", "mpost", "-ini", "-interaction=batchmode"])
        .arg(format!("-numbersystem={ns}"))
        .arg("f.mp")
        .current_dir(&dir)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
    else {
        return true;
    };
    let log = std::fs::read(dir.join("f.log")).unwrap_or_default();
    let log = String::from_utf8_lossy(&log);
    !matches!(status.code(), Some(0..=2))
        || log.contains("This can't happen")
        || log.contains("I can't go on meeting you")
}
