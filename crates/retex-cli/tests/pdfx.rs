//! `--output-format=pdf-x4`, `pdf-x1a`: the document's PDF made a
//! PDF/X for the press.

use std::path::Path;
use std::process::Command;

use retex_image::pdf::{Object, PdfFile};

/// Builds `text` as `name.tex` with `args` in `dir`; returns the messages.
fn build(dir: &Path, name: &str, text: &str, args: &[&str]) -> String {
    std::fs::write(dir.join(format!("{name}.tex")), text).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_retex"))
        .args(args)
        .args(["--color=never", &format!("{name}.tex")])
        .env("RETEX_CACHE", dir.join("cache"))
        .current_dir(dir)
        .output()
        .unwrap();
    format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    )
}

const DOC: &str = "\\documentclass{article}\n\
    \\usepackage{xcolor}\n\
    \\begin{document}\n\
    Black, \\textcolor{red}{red} and \\textcolor[cmyk]{0,0.6,1,0}{orange}.\n\
    \\end{document}\n";

#[test]
fn pdf_x4_identification_and_rgb_tagged_as_srgb() {
    let dir = std::env::temp_dir().join(format!("retex-pdfx-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    let messages = build(&dir, "x4", DOC, &["--output-format=pdf-x4"]);
    assert!(!messages.contains("error"), "{messages}");
    let data = std::fs::read(dir.join("x4.pdf")).unwrap();
    assert!(data.starts_with(b"%PDF-1.6\n"));
    let pdf = PdfFile::parse(&data).unwrap();
    let get = |o: &Object| pdf.resolve(o).unwrap();
    let root = get(pdf.trailer().get(b"Root").unwrap());
    let catalog = root.as_dict().unwrap();

    // The output intent, with its CMYK profile.
    let intents = get(catalog.get(b"OutputIntents").unwrap());
    let Object::Array(intents) = &*intents else {
        panic!("{intents:?}")
    };
    let intent = get(&intents[0]);
    let intent = intent.as_dict().unwrap();
    assert_eq!(
        intent.get(b"S").and_then(Object::as_name),
        Some(&b"GTS_PDFX"[..])
    );
    let profile = get(intent.get(b"DestOutputProfile").unwrap());
    assert_eq!(profile.as_dict().unwrap().get(b"N"), Some(&Object::Int(4)));

    // The XMP packet names the variant and agrees on Trapped.
    let meta = get(catalog.get(b"Metadata").unwrap());
    let Object::Stream(s) = &*meta else { panic!() };
    let xmp = String::from_utf8_lossy(pdf.stream_data(s)).into_owned();
    assert!(xmp.contains("<pdfxid:GTS_PDFXVersion>PDF/X-4<"), "{xmp}");
    assert!(xmp.contains("<pdf:Trapped>False<"), "{xmp}");
    let info = get(pdf.trailer().get(b"Info").unwrap());
    assert_eq!(
        info.as_dict().unwrap().get(b"Trapped"),
        Some(&Object::Name(b"False".to_vec()))
    );

    // A TrimBox, and device RGB taken as sRGB.
    let page = pdf.page(1).unwrap();
    assert!(page.dict.get(b"TrimBox").is_some());
    let res = get(page.resources.as_ref().unwrap());
    let cs = get(res.as_dict().unwrap().get(b"ColorSpace").unwrap());
    let rgb = get(cs.as_dict().unwrap().get(b"DefaultRGB").unwrap());
    let Object::Array(rgb) = &*rgb else { panic!() };
    assert_eq!(rgb[0], Object::Name(b"ICCBased".to_vec()));
    // Text and drawings in CMYK, as the Ghent Workgroup asks: black in
    // black ink alone.
    let content = page_content(&pdf, 1);
    assert!(!content.contains(" rg\n"), "{content}");
    assert!(content.contains("0 0 0 1 k\n"), "{content}");

    // An unknown variant is reported.
    let messages = build(&dir, "x9", DOC, &["--output-format=pdf-x9"]);
    assert!(
        messages.contains("bad output format 'pdf-x9'"),
        "{messages}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// The content of page `n` of `pdf`, all its streams.
fn page_content(pdf: &PdfFile, n: u32) -> String {
    let page = pdf.page(n).unwrap();
    let refs = match page.dict.get(b"Contents").unwrap() {
        Object::Array(a) => a.clone(),
        c => match &*pdf.resolve(c).unwrap() {
            Object::Array(a) => a.clone(),
            _ => vec![c.clone()],
        },
    };
    let mut out = String::new();
    for r in refs {
        let Object::Ref(c, _) = r else { panic!() };
        let Object::Stream(s) = &*pdf.get(c).unwrap() else {
            panic!()
        };
        out += &String::from_utf8_lossy(&pdf.decode_stream(s).unwrap());
        out.push('\n');
    }
    out
}

/// Whether `o` (or anything in it) names an RGB colour space, or is
/// transparent: a soft mask, an alpha below 1, a transparency group.
fn forbidden_in_x1a(o: &Object, found: &mut Vec<String>) {
    match o {
        Object::Name(n) if n == b"DeviceRGB" || n == b"CalRGB" => found.push("RGB".into()),
        Object::Array(a) => a.iter().for_each(|v| forbidden_in_x1a(v, found)),
        Object::Dict(d) => {
            for (k, v) in &d.0 {
                match (k.as_slice(), v) {
                    (b"SMask", v) if v.as_name() != Some(b"None") => found.push("soft mask".into()),
                    (b"CA" | b"ca", v) if v.as_f64().is_some_and(|a| a < 1.0) => {
                        found.push("alpha".into());
                    }
                    (b"S", Object::Name(n)) if n == b"Transparency" => {
                        found.push("transparency group".into());
                    }
                    _ => {}
                }
                forbidden_in_x1a(v, found);
            }
        }
        Object::Stream(s) => forbidden_in_x1a(&Object::Dict(s.dict.clone()), found),
        _ => {}
    }
}

#[test]
fn pdf_x1a_cmyk_and_no_transparency() {
    let dir = std::env::temp_dir().join(format!("retex-pdfx1a-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let doc = "\\documentclass{article}\n\
        \\usepackage{tikz}\n\
        \\begin{document}\n\
        Black, \\textcolor{red}{red}, \\colorbox{blue!20}{a tint}.\n\n\
        \\begin{tikzpicture}\n\
          \\shade[left color=red, right color=blue] (0,0) rectangle (4,1);\n\
          \\fill[green!60!black] (0,-2) rectangle (3,-1);\n\
          \\fill[orange, opacity=0.5] (1,-2.5) circle (1);\n\
          \\node at (6,-1) {After the transparency};\n\
        \\end{tikzpicture}\n\
        \\end{document}\n";
    let messages = build(&dir, "x1a", doc, &["--output-format=pdf-x1a"]);
    assert!(!messages.contains("error"), "{messages}");
    assert!(
        messages.contains("transparency flattened: 1 region"),
        "{messages}"
    );
    let data = std::fs::read(dir.join("x1a.pdf")).unwrap();
    assert!(data.starts_with(b"%PDF-1.3\n"));
    let pdf = PdfFile::parse(&data).unwrap();
    let size = pdf.trailer().get(b"Size").and_then(Object::as_i64).unwrap();
    let mut found = Vec::new();
    for n in 1..size as u32 {
        if let Some(o) = pdf.get(n) {
            forbidden_in_x1a(&o, &mut found);
        }
    }
    assert!(found.is_empty(), "{found:?}");
    let info = pdf.resolve(pdf.trailer().get(b"Info").unwrap()).unwrap();
    let info = info.as_dict().unwrap();
    assert_eq!(
        info.get(b"GTS_PDFXVersion"),
        Some(&Object::String(b"(PDF/X-1:2001)".to_vec()))
    );
    // The page draws in CMYK: `k`, never `rg`.
    let content = page_content(&pdf, 1);
    assert!(
        content.contains(" k\n") && !content.contains(" rg\n"),
        "{content}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_document_that_claims_pdf_x4_is_made_one() {
    let dir = std::env::temp_dir().join(format!("retex-pdfx-claim-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let doc = format!("\\DocumentMetadata{{pdfstandard=X-4}}\n{DOC}");
    let messages = build(&dir, "claim", &doc, &[]);
    assert!(!messages.contains("error"), "{messages}");
    let data = std::fs::read(dir.join("claim.pdf")).unwrap();
    assert!(data.starts_with(b"%PDF-1.6\n"), "{messages}");
    let pdf = PdfFile::parse(&data).unwrap();
    let root = pdf.resolve(pdf.trailer().get(b"Root").unwrap()).unwrap();
    assert!(root.as_dict().unwrap().get(b"OutputIntents").is_some());
    let _ = std::fs::remove_dir_all(&dir);
}

/// A JPEG 2000 image has no `/ColorSpace` (its colour is in the file):
/// PDF/X-1a, which does not allow it, fails the build; PDF/X-4 keeps it.
#[test]
fn jpeg_2000_fails_pdf_x1a() {
    let dir = std::env::temp_dir().join(format!("retex-pdfx-jpx-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::copy(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/gradient.jp2"),
        dir.join("gradient.jp2"),
    )
    .unwrap();
    let doc = "\\documentclass{article}\n\
        \\usepackage{graphicx}\n\
        \\begin{document}\n\
        \\includegraphics[width=5cm]{gradient.jp2}\n\
        \\end{document}\n";
    let status = |format: &str| {
        Command::new(env!("CARGO_BIN_EXE_retex"))
            .args([
                &format!("--output-format={format}"),
                "--color=never",
                "jpx.tex",
            ])
            .env("RETEX_CACHE", dir.join("cache"))
            .current_dir(&dir)
            .output()
            .unwrap()
    };
    std::fs::write(dir.join("jpx.tex"), doc).unwrap();
    let out = status("pdf-x1a");
    let messages =
        String::from_utf8_lossy(&out.stderr).into_owned() + &String::from_utf8_lossy(&out.stdout);
    assert!(
        messages.contains("a JPEG 2000 image is not allowed in a PDF/X-1a"),
        "{messages}"
    );
    assert_eq!(out.status.code(), Some(1), "{messages}");
    let out = status("pdf-x4");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// The page's box `key`, as numbers.
fn page_box(pdf: &PdfFile, n: u32, key: &[u8]) -> Vec<f64> {
    let page = pdf.page(n).unwrap();
    let b = pdf.resolve(page.dict.get(key).unwrap()).unwrap();
    let Object::Array(a) = &*b else { panic!() };
    a.iter().map(|v| v.as_f64().unwrap()).collect()
}

/// `-output-format=pdf,pdf-x4 --bleed=3mm --crop-marks`: the PDF as it
/// is, and the PDF/X beside it with the page as its TrimBox, 3 mm of
/// bleed, room for crop marks, and the content moved with the boxes.
#[test]
fn bleed_crop_marks_and_two_outputs() {
    let dir = std::env::temp_dir().join(format!("retex-pdfx-bleed-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let doc = "\\documentclass{article}\n\
        \\usepackage[paperwidth=100mm,paperheight=50mm,margin=10mm]{geometry}\n\
        \\usepackage{hyperref}\n\
        \\begin{document}\n\
        \\href{https://example.org}{A link}.\n\
        \\end{document}\n";
    let args = ["--output-format=pdf,pdf-x4", "--bleed=3mm", "--crop-marks"];
    let messages = build(&dir, "card", doc, &args);
    assert!(!messages.contains("error"), "{messages}");
    assert!(
        messages.contains("wrote card.pdf and card.pdf-x4.pdf"),
        "{messages}"
    );
    assert!(
        messages.contains("3 mm of bleed and crop marks"),
        "{messages}"
    );
    // The PDF for the screen keeps its link and its size.
    let screen = PdfFile::parse(&std::fs::read(dir.join("card.pdf")).unwrap()).unwrap();
    assert!(screen.page(1).unwrap().dict.get(b"Annots").is_some());
    let w = 100.0 * 72.0 / 25.4;
    let h = 50.0 * 72.0 / 25.4;
    let media = page_box(&screen, 1, b"MediaBox");
    assert!((media[2] - w).abs() < 0.01, "{media:?}");

    let data = std::fs::read(dir.join("card.pdf-x4.pdf")).unwrap();
    let pdf = PdfFile::parse(&data).unwrap();
    let media = page_box(&pdf, 1, b"MediaBox");
    let bleed = page_box(&pdf, 1, b"BleedBox");
    let trim = page_box(&pdf, 1, b"TrimBox");
    let b = 3.0 * 72.0 / 25.4;
    assert_eq!(&media[..2], &[0.0, 0.0]);
    assert!((trim[2] - trim[0] - w).abs() < 0.01, "{trim:?}");
    assert!((trim[3] - trim[1] - h).abs() < 0.01, "{trim:?}");
    for i in 0..2 {
        assert!((trim[i] - bleed[i] - b).abs() < 0.01, "{bleed:?} {trim:?}");
        assert!((bleed[i + 2] - trim[i + 2] - b).abs() < 0.01);
        assert!(bleed[i] - media[i] > 5.0 * 72.0 / 25.4, "room for marks");
    }
    let content = page_content(&pdf, 1);
    assert!(content.contains("/RetexRegistration CS 1 SCN"), "{content}");
    let shift = format!("1 0 0 1 {} {} cm", trim[0], trim[1]);
    assert!(content.contains(&shift), "{shift}: {content}");
    assert!(pdf.page(1).unwrap().dict.get(b"Annots").is_none());
    let _ = std::fs::remove_dir_all(&dir);
}

/// `--output-intent` takes a registered printing condition by name.
#[test]
fn output_intent_by_name() {
    let dir = std::env::temp_dir().join(format!("retex-pdfx-intent-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let messages = build(
        &dir,
        "named",
        DOC,
        &["--output-format=pdf-x4", "--output-intent=fogra39"],
    );
    assert!(!messages.contains("error"), "{messages}");
    let data = std::fs::read(dir.join("named.pdf")).unwrap();
    let text = String::from_utf8_lossy(&data);
    assert!(
        text.contains("/OutputConditionIdentifier (FOGRA39)"),
        "{messages}"
    );
    let messages = build(
        &dir,
        "named",
        DOC,
        &["--output-format=pdf-x4", "--output-intent=FOGRA99"],
    );
    assert!(
        messages.contains("unknown printing condition 'FOGRA99'"),
        "{messages}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// The print checks of a PDF/X, reported with their source lines; and
/// `retex check` on a PDF that is not a PDF/X, and on one that is.
#[test]
fn print_checks_and_retex_check() {
    let dir = std::env::temp_dir().join(format!("retex-pdfx-checks-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let doc = "\\documentclass{article}\n\
        \\usepackage{xcolor}\n\
        \\begin{document}\n\
        A hairline: \\rule{3cm}{0.1pt}\n\n\
        {\\small\\color[cmyk]{0.6,0.4,0.4,1} Rich black text.}\n\
        \\end{document}\n";
    let messages = build(&dir, "checks", doc, &["--output-format=pdf,pdf-x4"]);
    assert!(
        messages.contains("warning (print): page 1: a line of 0.1 pt, thinner than 0.25 pt"),
        "{messages}"
    );
    assert!(messages.contains("--> checks.tex:4"), "{messages}");
    assert!(
        messages.contains("warning (print): page 1: text of 9 pt in rich black"),
        "{messages}"
    );
    assert!(messages.contains("--> checks.tex:6"), "{messages}");
    // No SyncTeX file was asked for, and none is written.
    assert!(!dir.join("checks.synctex.gz").exists());

    let check = |file: &str| {
        let out = Command::new(env!("CARGO_BIN_EXE_retex"))
            .args(["check", "--pdfx=x-4", file])
            .current_dir(&dir)
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&out.stdout).into_owned()
            + &String::from_utf8_lossy(&out.stderr);
        (out.status.code(), text)
    };
    let (code, text) = check("checks.pdf");
    assert_eq!(code, Some(1), "{text}");
    assert!(text.contains("not a PDF/X-4: no XMP metadata"), "{text}");
    assert!(text.contains("a line of 0.1 pt"), "{text}");
    let (code, text) = check("checks.pdf-x4.pdf");
    assert_eq!(code, Some(0), "{text}");
    assert!(!text.contains("not a PDF/X"), "{text}");
    assert!(text.contains("a line of 0.1 pt"), "{text}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Black text under 12 pt overprints in a PDF/X, unless
/// `--no-black-overprint`; larger text knocks out.
#[test]
fn small_black_text_overprints() {
    let dir = std::env::temp_dir().join(format!("retex-pdfx-op-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let doc = "\\documentclass{article}\n\
        \\usepackage{xcolor}\n\
        \\begin{document}\n\
        Small black text. {\\Huge Large.}\n\
        \\end{document}\n";
    let messages = build(&dir, "op", doc, &["--output-format=pdf-x4"]);
    assert!(
        messages.contains("black text under 12 pt and black lines under 2 pt set to overprint"),
        "{messages}"
    );
    let pdf = PdfFile::parse(&std::fs::read(dir.join("op.pdf")).unwrap()).unwrap();
    let content = page_content(&pdf, 1);
    assert!(content.contains("/RXop011 gs"), "{content}");
    assert!(content.contains("/RXop000 gs"), "{content}");
    let page = pdf.page(1).unwrap();
    let res = pdf.resolve(page.resources.as_ref().unwrap()).unwrap();
    let ext = pdf
        .resolve(res.as_dict().unwrap().get(b"ExtGState").unwrap())
        .unwrap();
    let on = pdf
        .resolve(ext.as_dict().unwrap().get(b"RXop011").unwrap())
        .unwrap();
    let on = on.as_dict().unwrap();
    assert_eq!(on.get(b"op"), Some(&Object::Bool(true)));
    assert_eq!(on.get(b"OPM"), Some(&Object::Int(1)));

    let messages = build(
        &dir,
        "op",
        doc,
        &["--output-format=pdf-x4", "--no-black-overprint"],
    );
    assert!(!messages.contains("overprint"), "{messages}");
    let pdf = PdfFile::parse(&std::fs::read(dir.join("op.pdf")).unwrap()).unwrap();
    assert!(!page_content(&pdf, 1).contains("RXop"));
    let _ = std::fs::remove_dir_all(&dir);
}

/// A CFF font of 2048 units per em (Inter) in a PDF/X: its text is set at
/// the size it is drawn at, so that only the small white text is
/// reported, at its size (the PDF for the screen sets 16 pt at 7.8).
#[test]
fn fonts_of_2048_units_per_em_at_their_size() {
    let dir = std::env::temp_dir().join(format!("retex-pdfx-upm-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let doc = "\\documentclass{article}\n\
        \\usepackage{fontspec,xcolor}\n\
        \\setmainfont{Inter}[Extension=.otf,UprightFont=*-Regular]\n\
        \\begin{document}\n\
        \\colorbox{black}{\\color{white}\\fontsize{16}{18}\\selectfont Large white text}\n\n\
        \\colorbox{black}{\\color{white}\\fontsize{6}{7}\\selectfont Small white text}\n\
        \\end{document}\n";
    let messages = build(&dir, "upm", doc, &["--output-format=pdf,pdf-x4"]);
    if messages.contains("error") {
        eprintln!("Inter not installed? skipping: {messages}");
        return;
    }
    assert!(
        messages.contains("in fonts written with the FontMatrix of their units per em: 1 font"),
        "{messages}"
    );
    let warnings: Vec<&str> = messages
        .lines()
        .filter(|l| l.starts_with("warning (print)"))
        .collect();
    assert_eq!(
        warnings,
        ["warning (print): page 1: white text of 6 pt"],
        "{messages}"
    );
    // The screen's PDF keeps LuaTeX's sizes: both lines are small as set.
    let out = Command::new(env!("CARGO_BIN_EXE_retex"))
        .args(["check", "--pdfx=x-4", "upm.pdf"])
        .current_dir(&dir)
        .output()
        .unwrap();
    let text =
        String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr);
    assert!(text.contains("white text of 2.9 pt (2 texts)"), "{text}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A transparent rectangle under a rotation: the region drawn as an image
/// was the box of two of its corners, a sliver of the rectangle.
#[test]
fn a_rotated_transparent_rectangle_is_flattened_whole() {
    let dir = std::env::temp_dir().join(format!("retex-pdfx-rotated-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let doc = "\\documentclass{article}\n\
        \\usepackage{tikz}\n\
        \\begin{document}\n\
        \\vspace*{5cm}\\hspace*{5cm}\\begin{tikzpicture}\n\
        \\begin{scope}[opacity=0.5,transform canvas={rotate=45}]\n\
        \\color{red}\\pgfpathrectangle{\\pgfpointorigin}{\\pgfpoint{3cm}{3cm}}\\pgfusepath{fill}\n\
        \\end{scope}\n\
        \\end{tikzpicture}\n\
        \\end{document}\n";
    let messages = build(&dir, "rotated", doc, &["--output-format=pdf-x1a"]);
    assert!(
        messages.contains("transparency flattened: 1 region"),
        "{messages}"
    );
    let pdf = PdfFile::parse(&std::fs::read(dir.join("rotated.pdf")).unwrap()).unwrap();
    let size = pdf.trailer().get(b"Size").and_then(Object::as_i64).unwrap();
    let image = (1..size as u32)
        .filter_map(|n| pdf.get(n))
        .find_map(|o| match &*o {
            Object::Stream(s) => {
                let side = |k: &[u8]| s.dict.get(k).and_then(Object::as_i64);
                side(b"Width").zip(side(b"Height"))
            }
            _ => None,
        });
    // The diagonal of the square, 3 cm × √2, at 400 dpi: 668 pixels.
    let (w, h) = image.expect("an image");
    assert!((660..690).contains(&w), "{w} × {h}");
    assert!((660..690).contains(&h), "{w} × {h}");
    let _ = std::fs::remove_dir_all(&dir);
}
