//! The output formats converted from the PDF file after the final pass (SVG,
//! OpenDocument, HTML, Markdown, OOXML).

use crate::cmdline::Args;
use crate::pass::PassResult;
use crate::{cmdline, texlive};

/// Whether the PDF is converted after the final pass (`--output-format`
/// `svg`, `odp`, `odt`, `html`, `epub`, `md`, `docx`, `pptx`), outside the
/// library (which converts on demand).
pub(crate) fn converted(args: &Args) -> bool {
    !args.embedded
        && args
            .output_format
            .is_some_and(|f| f == cmdline::OutputFormat::Svg || cmdline::OutputFormat::is_odf(f))
}

/// The scratch file a converted PDF is written to: `job.pdf.convert`
/// beside where `job.pdf` would go.
pub(crate) fn intermediate_pdf(pdf: &std::path::Path) -> std::path::PathBuf {
    pdf.with_extension("pdf.convert")
}

/// `--output-format=svg`: after the final pass, the PDF file becomes one
/// SVG document of all pages (see `retex-svg`), written in its place
/// (`--output-format=odp` or `odt`: an OpenDocument file, see
/// `retex-odf`).
pub(crate) fn svg_output(args: &Args, r: &mut PassResult) {
    // Embedded, the PDF stays: the library converts it on demand.
    if args.embedded {
        return;
    }
    if args
        .output_format
        .is_some_and(cmdline::OutputFormat::is_odf)
    {
        return odf_output(args, r);
    }
    if args.output_format != Some(cmdline::OutputFormat::Svg) {
        return;
    }
    let Some((name, pages, _)) = r.output.clone() else {
        return;
    };
    let dir = std::path::PathBuf::from(args.output_dir.as_deref().unwrap_or("."));
    let pdf_path = intermediate_pdf(&dir.join(&name));
    let pdf = match retex_pdf_reader::PdfFile::open(&pdf_path) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("retex: {}: {e}", pdf_path.display());
            return;
        }
    };
    let c = retex_svg::convert(&pdf);
    for w in &c.warnings {
        eprintln!("retex: SVG output: {w}");
    }
    let svg_name = std::path::Path::new(&name)
        .with_extension("svg")
        .to_string_lossy()
        .into_owned();
    let svg_path = dir.join(&svg_name);
    if let Err(e) = std::fs::write(&svg_path, &c.svg) {
        eprintln!("retex: {}: {e}", svg_path.display());
        return;
    }
    let _ = std::fs::remove_file(&pdf_path);
    r.output = Some((svg_name, pages, c.svg.len() as u64));
}

/// `--output-format=odp`, `odt`, `html`, `epub`, `md`, `docx` or `pptx`: after
/// the final pass, the PDF file becomes an ODP presentation, an ODT text
/// document, an HTML document, an EPUB publication, a Markdown document and its pictures, a
/// DOCX text document or a PPTX presentation (see `retex-odf`), written
/// in its place.
fn odf_output(args: &Args, r: &mut PassResult) {
    let Some((name, pages, _)) = r.output.clone() else {
        return;
    };
    let dir = std::path::PathBuf::from(args.output_dir.as_deref().unwrap_or("."));
    let pdf_path = intermediate_pdf(&dir.join(&name));
    let pdf = match retex_pdf_reader::PdfFile::open(&pdf_path) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("retex: {}: {e}", pdf_path.display());
            return;
        }
    };
    // Files the document refers to (movies): from its directory.
    let doc_dir = args
        .rest
        .iter()
        .find(|a| !a.starts_with(['\\', '&']))
        .and_then(|a| {
            std::path::Path::new(a)
                .parent()
                .map(std::path::Path::to_path_buf)
        })
        .unwrap_or_default();
    let format = args.output_format.unwrap_or(cmdline::OutputFormat::Odt);
    let ext = format.ext();
    let out_name = std::path::Path::new(&name)
        .with_extension(ext)
        .to_string_lossy()
        .into_owned();
    // Markdown's pictures, and HTML's files: in `<job>_files/` beside it.
    let stem = std::path::Path::new(&name)
        .file_stem()
        .map_or_else(|| r.job.clone(), |s| s.to_string_lossy().into_owned());
    let media = format!("{stem}_files");
    let (data, mut files, warnings) = convert_odf(
        &pdf,
        format,
        &doc_dir,
        &media,
        (&args.html, &args.epub),
        &stem,
        (args.overlay_slides, !args.formula_pictures),
    );
    // Markdown's pictures are named in their directory.
    if format == cmdline::OutputFormat::Markdown {
        for f in &mut files {
            f.0 = format!("{media}/{}", f.0);
        }
    }
    let label = match format {
        cmdline::OutputFormat::Markdown => "Markdown".to_owned(),
        _ => ext.to_ascii_uppercase(),
    };
    for w in &warnings {
        eprintln!("retex: {label} output: {w}");
    }
    let out_path = dir.join(&out_name);
    if let Err(e) = std::fs::write(&out_path, &data) {
        eprintln!("retex: {}: {e}", out_path.display());
        return;
    }
    // The files of an earlier build go: the pictures, the HTML pages
    // after the first. Only a format that writes `<job>_files/` empties
    // it, so that an ODT or DOCX built beside a split HTML leaves the
    // HTML's files alone.
    let writes_media = match format {
        cmdline::OutputFormat::Markdown => true,
        cmdline::OutputFormat::Html => {
            args.html.files || args.html.split != retex_odf::HtmlSplit::None
        }
        _ => false,
    };
    let media_dir = dir.join(&media);
    if writes_media && media_dir.is_dir() {
        let _ = std::fs::remove_dir_all(&media_dir);
    }
    if format == cmdline::OutputFormat::Html {
        remove_html_pages(&dir, &stem);
    }
    for (file, bytes) in &files {
        let p = dir.join(file);
        if let Some(parent) = p.parent()
            && let Err(e) = std::fs::create_dir_all(parent)
        {
            eprintln!("retex: {}: {e}", parent.display());
            return;
        }
        if let Err(e) = std::fs::write(&p, bytes) {
            eprintln!("retex: {}: {e}", p.display());
        }
    }
    let _ = std::fs::remove_file(&pdf_path);
    r.output = Some((out_name, pages, data.len() as u64));
}

/// Removes the HTML pages `<stem>-N.html` in `dir` that retex wrote (an
/// earlier build's, split into more pages).
fn remove_html_pages(dir: &std::path::Path, stem: &str) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for e in entries.flatten() {
        let name = e.file_name();
        let name = name.to_string_lossy();
        let page = name
            .strip_prefix(stem)
            .and_then(|r| r.strip_prefix('-'))
            .and_then(|r| r.strip_suffix(".html"))
            .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()));
        if !page {
            continue;
        }
        // Only a page of retex's.
        let ours = std::fs::read(e.path()).is_ok_and(|d| {
            let head = &d[..d.len().min(400)];
            String::from_utf8_lossy(head).contains("<meta name=\"generator\" content=\"retex ")
        });
        if ours {
            let _ = std::fs::remove_file(e.path());
        }
    }
}

/// A converted document: the file, the files that go with it (paths
/// relative to the output directory: Markdown's pictures, HTML's pages
/// and files) and the warnings.
type Converted = (Vec<u8>, Vec<(String, Vec<u8>)>, Vec<String>);

/// `pdf`, typeset with retex-odf's support code, converted to `format`
/// (Markdown's pictures in directory `media`, HTML and EPUB as `html` and
/// `epub` say, Markdown's references to pages as EPUB's, HTML's
/// files named after `stem`); the files it refers to are read from
/// `doc_dir`; presentations with a slide per page with
/// `slide_per_page` (`--overlays=slides`), formulas that word processors
/// edit with `editable_formulas` (not with `--formulas=pictures`).
pub(crate) fn convert_odf(
    pdf: &retex_pdf_reader::PdfFile,
    format: cmdline::OutputFormat,
    doc_dir: &std::path::Path,
    media: &str,
    (html, epub): (&retex_odf::HtmlOptions, &retex_odf::EpubOptions),
    stem: &str,
    (slide_per_page, editable_formulas): (bool, bool),
) -> Converted {
    // The fonts' files, to embed, by PostScript name: those the document
    // was typeset with, else (Type 1 fonts' substitutes) an installed one.
    let list = crate::fontlist::FontList::read(pdf);
    let names = std::cell::OnceCell::new();
    let find_font = |ps: &str| -> Option<retex_odf::FontFile> {
        if let Some(f) = list.find(ps) {
            return Some(f);
        }
        let db = names.get_or_init(|| {
            let Some(mut k) = texlive::kpathsea() else {
                return std::sync::Arc::default();
            };
            let dirs = retex_font::loader::name_dirs(&mut k);
            retex_font::names::NameDatabase::shared(dirs, k.cache_dir())
        });
        let want = retex_font::names::normalize(ps);
        // A file of one font (not the whole of a collection).
        let e = db
            .entries
            .iter()
            .find(|e| e.psname == want && !e.in_collection())?;
        Some(std::fs::read(&e.path).ok()?.into())
    };
    let read_file = |name: &str| -> Option<Vec<u8>> {
        let p = std::path::Path::new(name);
        std::fs::read(if p.is_absolute() {
            p.to_path_buf()
        } else {
            doc_dir.join(p)
        })
        .ok()
    };
    let opts = retex_odf::Options {
        find_font: &find_font,
        read_file: &read_file,
        slide_per_page,
        editable_formulas,
    };
    match format {
        cmdline::OutputFormat::Markdown => {
            let m = retex_odf::markdown(pdf, &opts, media, epub.page_references);
            (m.text.into_bytes(), m.files, m.warnings)
        }
        cmdline::OutputFormat::Html => {
            let mut h = retex_odf::html_files(pdf, &opts, html, stem);
            let page = h.files.remove(0).1;
            (page, h.files, h.warnings)
        }
        f => {
            let c = match f {
                cmdline::OutputFormat::Odp => retex_odf::odp(pdf, &opts),
                cmdline::OutputFormat::Docx => retex_odf::docx(pdf, &opts),
                cmdline::OutputFormat::Epub => retex_odf::epub(pdf, &opts, epub, stem),
                cmdline::OutputFormat::Pptx => retex_odf::pptx(pdf, &opts),
                _ => retex_odf::odt(pdf, &opts),
            };
            (c.data, Vec::new(), c.warnings)
        }
    }
}
