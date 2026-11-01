//! `--pdfx=x-4` (or `x-1a`): the document's PDF made into a PDF/X for
//! the press (retex-pdfx), once the last pass has written it.
//!
//! The output intent is TeX Live's `FOGRA39L_coated.icc` (from the
//! colorprofiles package, free to embed) unless `--output-intent=FILE.icc`
//! names another profile; device RGB is taken as sRGB (`sRGB.icc`).

use std::path::Path;

use retex_engine::diag::{Diagnostic, Severity};
use retex_kpath::{FileFormat, Kpathsea};
use retex_pdfx::{Options, Variant};

use crate::cmdline::Args;

/// The variant `--pdfx` asks for, if any (an unknown one is reported by
/// [`make`]).
pub fn wanted(args: &Args) -> bool {
    args.pdfx.is_some()
}

/// Makes `pdf` a PDF/X as `args` ask; returns what to report.
pub fn make(pdf: &Path, args: &Args, main: &str) -> Vec<Diagnostic> {
    let problem = |message: String, help: &str| {
        let mut d = Diagnostic::new(Severity::Error, message);
        d.origin = Some("PDF/X".to_owned());
        d.file = Some(main.to_owned());
        if !help.is_empty() {
            d.help.push(help.to_owned());
        }
        vec![d]
    };
    let asked = args.pdfx.as_deref().unwrap_or_default();
    let Some(variant) = Variant::parse(asked) else {
        return problem(
            format!("unknown PDF/X variant '{asked}'"),
            "use --pdfx=x-4 or --pdfx=x-1a",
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
