//! `--output-format=pdf-x4` (or `pdf-x1a`): the document's PDF made
//! into a PDF/X for the press (retex-pdfx), once the last pass has
//! written it.
//!
//! The output intent is TeX Live's `FOGRA39L_coated.icc` (from the
//! colorprofiles package, free to embed) unless `--output-intent` names
//! another profile (`FILE.icc`) or a registered printing condition
//! (`FOGRA51`, `GRACoL`), whose profile is looked for in the TeX tree and
//! the system's ICC directories; device RGB is taken as sRGB (`sRGB.icc`).
//!
//! `--bleed=3mm` and `--crop-marks` apply to the PDF/X, and with
//! `-output-format=pdf,pdf-x4` the PDF/X is a second file,
//! `NAME.pdf-x4.pdf`, next to the PDF for the screen (which keeps its
//! links).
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

/// Whether the build keeps the SyncTeX records for the places of the
/// print checks: a PDF/X is asked for, or the main file looks as if it
/// claims to be one.
pub fn sources_wanted(args: &Args) -> bool {
    if args.ini {
        return false;
    }
    if args.pdfx.is_some() {
        return true;
    }
    let Some(first) = args.rest.first().filter(|f| !f.starts_with(['\\', '&'])) else {
        return false;
    };
    let text = std::fs::read(first).or_else(|_| std::fs::read(format!("{first}.tex")));
    text.is_ok_and(|t| {
        let t = String::from_utf8_lossy(&t);
        t.contains("pdfstandard=X") || t.contains("pdfstandard=x") || t.contains("{pdfx}")
    })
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

/// Printing conditions of the ICC's registry by the names printers use:
/// the names accepted (compared without case, spaces, hyphens and
/// underscores), the `OutputConditionIdentifier`, a description, and the
/// file names of the profiles that characterize it (as TeX Live's
/// colorprofiles package and the colord and Ghostscript packages of
/// Linux distributions ship them, and as the ECI distributes them).
const REGISTERED: &[(&[&str], &str, &str, &[&str])] = &[
    (
        &["FOGRA39", "FOGRA39L", "ISOcoatedv2"],
        "FOGRA39",
        "Coated FOGRA39 (ISO 12647-2:2004)",
        &[
            "FOGRA39L_coated.icc",
            "ISOcoated_v2_eci.icc",
            "CoatedFOGRA39.icc",
        ],
    ),
    (
        &["FOGRA51", "PSOcoatedv3"],
        "FOGRA51",
        "PSO Coated v3 (ISO 12647-2:2013, FOGRA51)",
        &["PSOcoated_v3.icc"],
    ),
    (
        &["FOGRA52", "PSOuncoatedv3"],
        "FOGRA52",
        "PSO Uncoated v3 (ISO 12647-2:2013, FOGRA52)",
        &["PSOuncoated_v3_FOGRA52.icc"],
    ),
    (
        &["FOGRA27", "FOGRA27L"],
        "FOGRA27",
        "Coated FOGRA27 (ISO 12647-2:2004)",
        &["FOGRA27L_coated.icc"],
    ),
    (
        &["FOGRA28", "FOGRA28L"],
        "FOGRA28",
        "Web coated FOGRA28 (ISO 12647-2:2004)",
        &["FOGRA28L_webcoated.icc"],
    ),
    (
        &["FOGRA29", "FOGRA29L"],
        "FOGRA29",
        "Uncoated FOGRA29 (ISO 12647-2:2004)",
        &["FOGRA29L_uncoated.icc"],
    ),
    (
        &["FOGRA30", "FOGRA30L"],
        "FOGRA30",
        "Uncoated yellowish FOGRA30 (ISO 12647-2:2004)",
        &["FOGRA30L_uncoated_yellowish.icc"],
    ),
    (
        &["FOGRA40", "FOGRA40L"],
        "FOGRA40",
        "Super calendered FOGRA40 (ISO 12647-2:2004)",
        &["FOGRA40L_SC_paper.icc"],
    ),
    (
        &["FOGRA45", "FOGRA45L"],
        "FOGRA45",
        "Light weight coated FOGRA45 (ISO 12647-2:2004)",
        &["FOGRA45L_lwc.icc"],
    ),
    (
        &["FOGRA47", "FOGRA47L"],
        "FOGRA47",
        "Uncoated FOGRA47 (ISO 12647-2:2004)",
        &["FOGRA47L_uncoated.icc"],
    ),
    (
        &["GRACoL", "CGATSTR006", "GRACoL2006"],
        "CGATS TR 006",
        "GRACoL coated (CGATS TR 006)",
        &["GRACoL_TR006_coated.icc", "GRACoL2006_Coated1v2.icc"],
    ),
    (
        &["GRACoL2013", "CRPC6", "CGATS21CRPC6"],
        "CGATS21_CRPC6",
        "GRACoL 2013 (CGATS 21-2, CRPC6)",
        &["GRACoL2013_CRPC6.icc"],
    ),
    (
        &["SWOP", "SWOP3", "CGATSTR003"],
        "CGATS TR 003",
        "SWOP grade 3 coated (CGATS TR 003)",
        &["SWOP_TR003_coated_3.icc"],
    ),
    (
        &["SWOP5", "CGATSTR005"],
        "CGATS TR 005",
        "SWOP grade 5 coated (CGATS TR 005)",
        &["SWOP_TR005_coated_5.icc"],
    ),
    (
        &["SNAP", "CGATSTR002"],
        "CGATS TR 002",
        "SNAP newsprint (CGATS TR 002)",
        &["SNAP_TR002_newsprint.icc"],
    ),
    (
        &["IFRA26"],
        "IFRA26",
        "Newsprint IFRA26 (ISO 12647-3:2004)",
        &["IFRA26S_2004_newsprint.icc"],
    ),
];

/// The registered printing condition named `name`: its identifier, its
/// description and the file names of its profile.
pub fn registered(name: &str) -> Option<(&'static str, &'static str, &'static [&'static str])> {
    let norm = |s: &str| {
        s.chars()
            .filter(|c| !matches!(c, ' ' | '-' | '_'))
            .collect::<String>()
            .to_ascii_uppercase()
    };
    let n = norm(name);
    REGISTERED
        .iter()
        .find(|(names, ..)| names.iter().any(|m| norm(m) == n))
        .map(|&(_, id, desc, files)| (id, desc, files))
}

/// The names of the registered printing conditions, for messages.
fn registered_names() -> String {
    REGISTERED
        .iter()
        .map(|(names, ..)| names[0])
        .collect::<Vec<_>>()
        .join(", ")
}

/// The directories where systems keep ICC profiles.
fn system_profile_dirs() -> Vec<std::path::PathBuf> {
    let mut dirs: Vec<std::path::PathBuf> = Vec::new();
    let home = std::env::var_os("HOME").map(std::path::PathBuf::from);
    if cfg!(windows) {
        if let Some(w) = std::env::var_os("WINDIR") {
            dirs.push(Path::new(&w).join("System32/spool/drivers/color"));
        }
    } else if cfg!(target_os = "macos") {
        dirs.push("/Library/ColorSync/Profiles".into());
        if let Some(h) = &home {
            dirs.push(h.join("Library/ColorSync/Profiles"));
        }
    } else {
        for d in ["/usr/share/color/icc", "/usr/local/share/color/icc"] {
            dirs.push(d.into());
        }
        if let Some(h) = &home {
            dirs.push(h.join(".local/share/icc"));
            dirs.push(h.join(".color/icc"));
        }
    }
    // One level of subdirectories (colord/, ghostscript/).
    let mut all = Vec::new();
    for d in dirs {
        if let Ok(rd) = std::fs::read_dir(&d) {
            all.extend(rd.flatten().map(|e| e.path()).filter(|p| p.is_dir()));
        }
        all.insert(0, d);
    }
    all
}

/// The output intent of `args`: the profile, the printing condition and
/// its identifier; or what went wrong.
fn output_intent(
    args: &Args,
    find: &mut dyn FnMut(&str) -> Option<Vec<u8>>,
) -> Result<(Vec<u8>, String, String), (String, String)> {
    let asked = args.output_intent.as_deref().unwrap_or("FOGRA39");
    let is_file = Path::new(asked)
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("icc") || e.eq_ignore_ascii_case("icm"))
        || asked.contains(['/', '\\']);
    if is_file {
        let Some(data) = find(asked) else {
            return Err((
                format!("output intent profile '{asked}' not found"),
                String::new(),
            ));
        };
        let name = Path::new(asked)
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        return Ok((data, name.clone(), name));
    }
    let Some((id, desc, files)) = registered(asked) else {
        return Err((
            format!("unknown printing condition '{asked}'"),
            format!(
                "name a profile with --output-intent=FILE.icc, or a registered condition: {}",
                registered_names()
            ),
        ));
    };
    for f in files {
        if let Some(data) = find(f) {
            return Ok((data, desc.to_owned(), id.to_owned()));
        }
        for d in system_profile_dirs() {
            if let Ok(data) = std::fs::read(d.join(f)) {
                return Ok((data, desc.to_owned(), id.to_owned()));
            }
        }
    }
    Err((
        format!("no ICC profile found for {id} ({})", files.join(" or ")),
        "put the profile in the document's directory or the system's ICC directory, \
         or name it with --output-intent=FILE.icc"
            .to_owned(),
    ))
}

/// The name of the PDF/X written next to `pdf` by
/// `-output-format=pdf,pdf-x4`: `NAME.pdf-x4.pdf`.
pub fn separate_name(pdf: &Path, variant: Variant) -> std::path::PathBuf {
    let stem = pdf
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let v = match variant {
        Variant::X4 => "pdf-x4",
        Variant::X1a => "pdf-x1a",
    };
    pdf.with_file_name(format!("{stem}.{v}.pdf"))
}

/// A PDF/X made by [`make`].
pub struct Made {
    /// Where it was written.
    pub path: std::path::PathBuf,
    /// The file.
    pub data: Vec<u8>,
    /// Per page: how far the content moved (with a bleed), and the top of
    /// the page as designed (where SyncTeX's vertical positions start).
    pub pages: Vec<((f64, f64), f64)>,
}

/// The top edge of each page's MediaBox in PDF `data`.
fn page_tops(data: &[u8]) -> Vec<f64> {
    let Ok(file) = retex_image::pdf::PdfFile::parse(data) else {
        return Vec::new();
    };
    let Ok(t) = retex_pdfx::table::Table::read(&file) else {
        return Vec::new();
    };
    t.pages()
        .iter()
        .map(
            |(_, p)| match p.get(b"MediaBox").and_then(|b| t.resolve(b)) {
                Some(retex_image::pdf::Object::Array(a)) => a
                    .get(3)
                    .and_then(retex_image::pdf::Object::as_f64)
                    .unwrap_or(0.0),
                _ => 0.0,
            },
        )
        .collect()
}

/// Makes `pdf` a PDF/X of variant `asked`, as `args` say: in place, or
/// as a second file with `-output-format=pdf,pdf-x4`. Returns what to
/// report, and the PDF/X if one was written.
pub fn make(pdf: &Path, asked: &str, args: &Args, main: &str) -> (Vec<Diagnostic>, Option<Made>) {
    let problem = |message: String, help: &str| {
        let mut d = Diagnostic::new(Severity::Error, message);
        d.origin = Some("PDF/X".to_owned());
        d.file = Some(main.to_owned());
        if !help.is_empty() {
            d.help.push(help.to_owned());
        }
        (vec![d], None)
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
    // A profile the tree lacks (the bundle `core` has no colorprofiles,
    // nor has a tree of retex's own at first) is downloaded as a TeX file
    // the document asks for is (#67).
    if let Some(k) = kpse.as_mut() {
        crate::texlive::install_hook(k);
    }
    let mut find = |name: &str| -> Option<Vec<u8>> {
        let p = Path::new(name);
        let path = if p.is_file() {
            p.to_path_buf()
        } else {
            kpse.as_mut()?.find_file(name, FileFormat::Tex)?
        };
        std::fs::read(path).ok()
    };
    let (output_profile, condition, condition_id) = match output_intent(args, &mut find) {
        Ok(i) => i,
        // The default.
        Err(_) if args.output_intent.is_none() => {
            return problem(
                "TeX Live's FOGRA39L_coated.icc (package colorprofiles) not found".into(),
                "install colorprofiles, or name a CMYK profile with --output-intent=FILE.icc",
            );
        }
        Err((m, h)) => return problem(m, &h),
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
        bleed: args.bleed.unwrap_or(0.0),
        crop_marks: args.crop_marks,
        black_overprint: !args.no_black_overprint,
    };
    let data = match std::fs::read(pdf) {
        Ok(d) => d,
        Err(e) => return problem(format!("{}: {e}", pdf.display()), ""),
    };
    let target = if args.pdfx_separate {
        separate_name(pdf, variant)
    } else {
        pdf.to_path_buf()
    };
    match retex_pdfx::conform(&data, &opts) {
        Ok(mut out) => {
            let out_problems = std::mem::take(&mut out.problems);
            if let Err(e) = std::fs::write(&target, &out.pdf) {
                return problem(format!("{}: {e}", target.display()), "");
            }
            let diag = |severity, n: String| {
                let mut d = Diagnostic::new(severity, n);
                d.origin = Some("PDF/X".to_owned());
                d.file = Some(main.to_owned());
                d
            };
            let mut found: Vec<Diagnostic> = out
                .notes
                .into_iter()
                .map(|n| diag(Severity::Note, n))
                .collect();
            for p in out_problems {
                found.push(diag(
                    Severity::Error,
                    format!("not a {}: {p}", variant.name()),
                ));
            }
            let pages = page_tops(&data)
                .into_iter()
                .enumerate()
                .map(|(i, top)| (out.pages.get(i).map_or((0.0, 0.0), |p| p.shift), top))
                .collect();
            let made = Made {
                path: target,
                data: out.pdf,
                pages,
            };
            (found, Some(made))
        }
        Err(e) => problem(
            format!("the PDF could not be made a {}: {e}", variant.name()),
            "",
        ),
    }
}
