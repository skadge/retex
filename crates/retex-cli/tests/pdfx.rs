//! `--pdfx`: the document's PDF made a PDF/X for the press.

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

    let messages = build(&dir, "x4", DOC, &["--pdfx=x-4"]);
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

    // An unknown variant is reported.
    let messages = build(&dir, "x9", DOC, &["--pdfx=x-9"]);
    assert!(
        messages.contains("unknown PDF/X variant 'x-9'"),
        "{messages}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}
