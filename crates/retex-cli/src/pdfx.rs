//! `--output-format=pdf-x4` (or `pdf-x1a`): the document's PDF made
//! into a PDF/X for the press (retex-pdfx), once the last pass has
//! written it.
//!
//! The output intent is TeX Live's `FOGRA39L_coated.icc` (from the
//! colorprofiles package, free to embed) unless `--output-intent=FILE.icc`
//! names another profile; device RGB is taken as sRGB (`sRGB.icc`).
//!
//! A document that claims to be a PDF/X-4 or a PDF/X-1a itself (with
//! `\DocumentMetadata{pdfstandard=X-4}`, or the pdfx package), without
//! the command-line option, is made one too: the claim is in its XMP
//! metadata (or, for PDF/X-1a, its Info dictionary), and the kernel and
//! pdfx leave out much of what the standard needs.

use std::path::Path;

use retex_engine::diag::{Diagnostic, Severity};
use retex_kpath::{FileFormat, Kpathsea};
use retex_pdfx::{Options, Variant};

use crate::cmdline::Args;

/// The PDF/X variant asked for: by the command line, or claimed by the
/// document (`pdf`, as written).
pub fn wanted(args: &Args, pdf: &Path) -> Option<String> {
    if let Some(v) = &args.pdfx {
        return Some(v.clone());
    }
    claimed(&std::fs::read(pdf).ok()?).map(|v| v.name().to_owned())
}

/// The PDF/X variant PDF `data` claims to be, if retex makes that one.
fn claimed(data: &[u8]) -> Option<Variant> {
    use retex_image::pdf::{Object, PdfFile};
    // Cheap first: the key, in an uncompressed XMP packet or in the Info
    // dictionary, or anywhere compressed (the kernel compresses its
    // packet unless told otherwise).
    let file = PdfFile::parse(data).ok()?;
    let mut texts = Vec::new();
    let root = file.trailer().get(b"Root").cloned()?;
    let catalog = file.resolve(&root)?;
    if let Some(m) = catalog.as_dict().and_then(|c| c.get(b"Metadata"))
        && let Some(Object::Stream(s)) = file.resolve(m).as_deref()
        && let Ok(x) = retex_image::pdf::filter::decode(&s.dict, file.stream_data(s))
    {
        texts.push(String::from_utf8_lossy(&x).into_owned());
    }
    if let Some(i) = file.trailer().get(b"Info").cloned()
        && let Some(info) = file.resolve(&i)
        && let Some(Object::String(v)) = info.as_dict().and_then(|d| d.get(b"GTS_PDFXVersion"))
    {
        texts.push(format!("GTS_PDFXVersion>{}<", String::from_utf8_lossy(v)));
    }
    // The key is named in schema declarations too (the kernel's packet
    // declares it for PDF/A): every occurrence is looked at.
    for x in texts {
        for (at, _) in x.match_indices("GTS_PDFXVersion") {
            let v: String = x[at + "GTS_PDFXVersion".len()..]
                .trim_start_matches(['>', '=', '"', ' '])
                .chars()
                .take_while(|c| !matches!(c, '<' | '"' | ')'))
                .collect();
            match v.trim() {
                "PDF/X-4" => return Some(Variant::X4),
                v if v.starts_with("PDF/X-1") => return Some(Variant::X1a),
                _ => {}
            }
        }
    }
    None
}

/// Makes `pdf` a PDF/X of variant `asked`, as `args` say; returns what
/// to report.
pub fn make(pdf: &Path, asked: &str, args: &Args, main: &str) -> Vec<Diagnostic> {
    let problem = |message: String, help: &str| {
        let mut d = Diagnostic::new(Severity::Error, message);
        d.origin = Some("PDF/X".to_owned());
        d.file = Some(main.to_owned());
        if !help.is_empty() {
            d.help.push(help.to_owned());
        }
        vec![d]
    };
    let Some(variant) = Variant::parse(asked) else {
        return problem(
            format!("unknown PDF/X variant '{asked}'"),
            "use -output-format=pdf-x4 or -output-format=pdf-x1a",
        );
    };
    let mut kopts = retex_kpath::Options::lualatex();
    kopts.cache_dir = Some(crate::cache_dir().join("kpse"));
    let mut kpse = Kpathsea::new(kopts).ok();
    let mut find = |name: &str| -> Option<Vec<u8>> {
        let p = Path::new(name);
        let path = if p.is_file() {
            p.to_path_buf()
        } else {
            kpse.as_mut()?.find_file(name, FileFormat::Tex)?
        };
        std::fs::read(path).ok()
    };
    let (output_profile, condition, condition_id) = match &args.output_intent {
        Some(f) => {
            let Some(data) = find(f) else {
                return problem(format!("output intent profile '{f}' not found"), "");
            };
            let name = Path::new(f)
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default();
            (data, name.clone(), name)
        }
        None => {
            let Some(data) = find("FOGRA39L_coated.icc") else {
                return problem(
                    "TeX Live's FOGRA39L_coated.icc (package colorprofiles) not found".into(),
                    "install colorprofiles, or name a CMYK profile with --output-intent=FILE.icc",
                );
            };
            (data, "FOGRA39L Coated".into(), "FOGRA39".into())
        }
    };
    let Some(rgb_profile) = find("sRGB.icc") else {
        return problem(
            "TeX Live's sRGB.icc (package colorprofiles) not found".into(),
            "install the colorprofiles package",
        );
    };
    let title = Path::new(main)
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let opts = Options {
        variant,
        title,
        output_profile,
        output_condition: condition,
        output_condition_id: condition_id,
        rgb_profile,
        dpi: 400.0,
        gwg: true,
        bleed: 0.0,
        crop_marks: false,
    };
    let data = match std::fs::read(pdf) {
        Ok(d) => d,
        Err(e) => return problem(format!("{}: {e}", pdf.display()), ""),
    };
    match retex_pdfx::conform(&data, &opts) {
        Ok(mut out) => {
            let out_problems = std::mem::take(&mut out.problems);
            if let Err(e) = std::fs::write(pdf, &out.pdf) {
                return problem(format!("{}: {e}", pdf.display()), "");
            }
            let diag = |severity, n: String| {
                let mut d = Diagnostic::new(severity, n);
                d.origin = Some("PDF/X".to_owned());
                d.file = Some(main.to_owned());
                d
            };
            let mut out: Vec<Diagnostic> = out
                .notes
                .into_iter()
                .map(|n| diag(Severity::Note, n))
                .collect();
            for p in out_problems {
                out.push(diag(
                    Severity::Error,
                    format!("not a {}: {p}", variant.name()),
                ));
            }
            out
        }
        Err(e) => problem(
            format!("the PDF could not be made a {}: {e}", variant.name()),
            "",
        ),
    }
}
