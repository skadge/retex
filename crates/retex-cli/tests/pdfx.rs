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
