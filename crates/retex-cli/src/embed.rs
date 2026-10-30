//! Embedding retex: compiling documents from another program.
//!
//! ```no_run
//! let doc = retex::Retex::new().compile(
//!     r"\documentclass{article}\begin{document}Hello, world!\end{document}",
//! )?;
//! std::fs::write("hello.pdf", doc.pdf())?;
//! std::fs::write("hello.svg", doc.to_svg()?)?;
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! A build is what `retex doc.tex` does, in the default output mode:
//! every pass the document needs, BibTeX, biber and makeindex in
//! process, readable diagnostics. Its files (the auxiliary files, the
//! PDF) go to a temporary directory, removed after the build; the
//! [`Document`] keeps the PDF and the diagnostics in memory.
//!
//! Builds run one at a time in a process: TeX reads and writes files
//! relative to the current directory, so a build changes the process's
//! current directory while it runs, to the document's directory (see
//! [`Retex::working_dir`]), and puts it back at the end. Each build runs
//! on a thread of its own, with the large stack TeX's recursion needs.

use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use crate::cmdline::{self, OutputFormat};

/// Builds run one at a time (see the module's documentation).
static BUILD: Mutex<()> = Mutex::new(());

/// A retex configuration, which compiles documents ([`Retex::compile`],
/// [`Retex::compile_file`]).
#[derive(Clone, Debug, Default)]
pub struct Retex {
    passes: Option<u32>,
    shell_escape: bool,
    accessible: bool,
    working_dir: Option<PathBuf>,
    job_name: Option<String>,
    files: Vec<(String, Vec<u8>)>,
    keep_files: Option<PathBuf>,
}

/// A compiled document: its PDF, what the build reported, and the other
/// output formats, made from the PDF when asked for.
#[derive(Debug)]
pub struct Document {
    pdf: Vec<u8>,
    pages: u32,
    passes: u32,
    seconds: f64,
    log: String,
    diagnostics: Vec<Diagnostic>,
    /// How to build it again, with the structure marks the OpenDocument,
    /// HTML and Markdown formats need.
    rebuild: (Retex, Source),
    marked: OnceLock<Result<Vec<u8>, Error>>,
}

/// Files by name, with their data.
type Files = Vec<(String, Vec<u8>)>;

/// A Markdown document and its pictures.
#[derive(Clone, Debug)]
pub struct Markdown {
    /// The text, which refers to the pictures as `<media>/<name>`.
    pub text: String,
    /// The pictures: file name (in the media directory) and data.
    pub files: Vec<(String, Vec<u8>)>,
}

/// How serious a diagnostic is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Severity {
    /// A hint about the source.
    Hint,
    /// For information.
    Note,
    /// Something that may be wrong in the output.
    Warning,
    /// An error: the output is probably not as intended.
    Error,
}

/// A diagnostic of the build: an error, warning or note of TeX, a
/// package, BibTeX or biber, with its place in the source.
#[derive(Clone, Debug)]
pub struct Diagnostic {
    /// How serious it is.
    pub severity: Severity,
    /// The message.
    pub message: String,
    /// Who reports it (`LaTeX`, `Package hyperref`, `BibTeX`), `None` for
    /// TeX itself.
    pub origin: Option<String>,
    /// The file, relative to the document's directory when it is in it.
    pub file: Option<String>,
    /// The line, from 1.
    pub line: Option<u32>,
    /// The column of the marked span, from 1.
    pub column: Option<u32>,
    /// The source line.
    pub source: Option<String>,
    /// More about it.
    pub notes: Vec<String>,
    /// How to fix it.
    pub help: Vec<String>,
}

/// Why a build or a conversion failed.
#[derive(Debug, Clone)]
pub enum Error {
    /// The build wrote no output: its diagnostics say why.
    Failed {
        /// The build's diagnostics.
        diagnostics: Vec<Diagnostic>,
        /// The log of its last pass.
        log: String,
    },
    /// A file could not be read or written.
    Io(String),
    /// retex itself failed (a bug: please report it).
    Internal(String),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Failed { diagnostics, .. } => {
                let first = diagnostics
                    .iter()
                    .find(|d| d.severity == Severity::Error)
                    .or(diagnostics.first());
                match first {
                    Some(d) => write!(f, "the build failed: {d}"),
                    None => write!(f, "the build failed and wrote no output"),
                }
            }
            Error::Io(e) => write!(f, "{e}"),
            Error::Internal(e) => write!(f, "internal error in retex: {e}"),
        }
    }
}

impl std::error::Error for Error {}

impl std::fmt::Display for Diagnostic {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if let Some(file) = &self.file {
            write!(f, "{file}:")?;
            if let Some(l) = self.line {
                write!(f, "{l}:")?;
            }
            write!(f, " ")?;
        }
        let kind = match self.severity {
            Severity::Error => "error",
            Severity::Warning => "warning",
            Severity::Note => "note",
            Severity::Hint => "hint",
        };
        write!(f, "{kind}: {}", self.message)
    }
}

/// What a build compiles.
#[derive(Clone, Debug)]
enum Source {
    /// The text of a document.
    Text(String),
    /// A document file.
    File(PathBuf),
}

impl Retex {
    /// The default configuration: as many passes as the document needs
    /// (up to 5), no shell escape, the document's directory as the current
    /// directory (the temporary directory for text).
    pub fn new() -> Retex {
        Retex::default()
    }

    /// At most `n` passes (default 5; 1 runs TeX once, as `lualatex`).
    pub fn passes(mut self, n: u32) -> Retex {
        self.passes = Some(n.max(1));
        self
    }

    /// Whether `\write18` runs programs (default: no).
    pub fn shell_escape(mut self, on: bool) -> Retex {
        self.shell_escape = on;
        self
    }

    /// Whether the PDF is tagged and checked for accessibility (PDF/UA-2,
    /// as `--accessible`; default: no).
    pub fn accessible(mut self, on: bool) -> Retex {
        self.accessible = on;
        self
    }

    /// The directory the document's files (pictures, bibliographies,
    /// inputs) are found in, relative names being relative to it. Default:
    /// the directory of the document file; for a document given as text,
    /// the build's temporary directory.
    pub fn working_dir(mut self, dir: impl Into<PathBuf>) -> Retex {
        self.working_dir = Some(dir.into());
        self
    }

    /// The job name (default: `document`, or the file's name): the name of
    /// the auxiliary files, as `\jobname` sees it.
    pub fn job_name(mut self, name: impl Into<String>) -> Retex {
        self.job_name = Some(name.into());
        self
    }

    /// A file the document reads (a picture, a `.bib` file, a package),
    /// put in the build's directory under `name` before the build.
    pub fn file(mut self, name: impl Into<String>, data: impl Into<Vec<u8>>) -> Retex {
        self.files.push((name.into(), data.into()));
        self
    }

    /// Keeps the build's files (auxiliary files, log, PDF) in `dir`
    /// instead of a temporary directory that is removed.
    pub fn keep_files(mut self, dir: impl Into<PathBuf>) -> Retex {
        self.keep_files = Some(dir.into());
        self
    }

    /// Compiles the document `source`, the text of a `.tex` file.
    pub fn compile(&self, source: &str) -> Result<Document, Error> {
        self.build(&Source::Text(source.to_owned()), false)
    }

    /// Compiles the document file `path`.
    pub fn compile_file(&self, path: impl AsRef<Path>) -> Result<Document, Error> {
        let path = std::path::absolute(path.as_ref()).map_err(|e| Error::Io(e.to_string()))?;
        if !path.is_file() {
            return Err(Error::Io(format!("{}: no such file", path.display())));
        }
        self.build(&Source::File(path), false)
    }

    /// Runs a build of `source` (with retex-odf's structure marks if
    /// `marked`).
    fn build(&self, source: &Source, marked: bool) -> Result<Document, Error> {
        let _one = BUILD.lock().unwrap_or_else(|e| e.into_inner());
        let dir = match &self.keep_files {
            Some(d) => {
                std::fs::create_dir_all(d).map_err(|e| io(d, &e))?;
                std::path::absolute(d).map_err(|e| io(d, &e))?
            }
            None => temp_dir()?,
        };
        let result = self.build_in(&dir, source, marked);
        if self.keep_files.is_none() {
            let _ = std::fs::remove_dir_all(&dir);
        }
        result
    }

    fn build_in(&self, dir: &Path, source: &Source, marked: bool) -> Result<Document, Error> {
        for (name, data) in &self.files {
            let p = dir.join(name);
            if let Some(parent) = p.parent() {
                std::fs::create_dir_all(parent).map_err(|e| io(parent, &e))?;
            }
            std::fs::write(&p, data).map_err(|e| io(&p, &e))?;
        }
        let (main, cwd, job) = match source {
            Source::Text(text) => {
                let job = self
                    .job_name
                    .clone()
                    .unwrap_or_else(|| "document".to_owned());
                let main = dir.join(format!("{job}.tex"));
                std::fs::write(&main, text).map_err(|e| io(&main, &e))?;
                let cwd = self
                    .working_dir
                    .clone()
                    .unwrap_or_else(|| dir.to_path_buf());
                (main, cwd, job)
            }
            Source::File(path) => {
                let job = self.job_name.clone().unwrap_or_else(|| {
                    path.file_stem().map_or_else(
                        || "document".to_owned(),
                        |s| s.to_string_lossy().into_owned(),
                    )
                });
                let cwd = self.working_dir.clone().unwrap_or_else(|| {
                    path.parent()
                        .map_or_else(|| dir.to_path_buf(), Path::to_path_buf)
                });
                (path.clone(), cwd, job)
            }
        };
        let cwd = std::path::absolute(&cwd).map_err(|e| io(&cwd, &e))?;
        // TeX's file names: forward slashes, no spaces in the main file's.
        let main_name = main.to_string_lossy().replace('\\', "/");
        let mut argv = vec![
            format!("--output-directory={}", dir.display()),
            format!("--jobname={job}"),
            "--interaction=nonstopmode".to_owned(),
        ];
        if let Some(n) = self.passes {
            argv.push(format!("--passes={n}"));
        }
        argv.push(
            if self.shell_escape {
                "--shell-escape"
            } else {
                "--no-shell-escape"
            }
            .to_owned(),
        );
        if self.accessible {
            argv.push("--accessible".to_owned());
        }
        if marked {
            argv.push("--output-format=odt".to_owned());
        }
        argv.push(main_name);
        let mut args = cmdline::parse_args(argv.into_iter()).map_err(Error::Internal)?;
        args.embedded = true;

        let saved = std::env::current_dir().ok();
        std::env::set_current_dir(&cwd).map_err(|e| io(&cwd, &e))?;
        let _back = CwdGuard(saved);
        crate::report::configure(crate::report::Config {
            format: crate::report::Format::Json,
            quiet: true,
            friendly: true,
            ..Default::default()
        });
        crate::report::reset();
        crate::json::start_capture();
        let worker = std::thread::Builder::new()
            .name("retex".to_owned())
            .stack_size(crate::ENGINE_STACK)
            .spawn(move || {
                let mut driver = crate::Driver::new(args, true, false, false);
                driver.run(false)
            });
        let joined = worker
            .map_err(|e| Error::Internal(e.to_string()))
            .map(std::thread::JoinHandle::join);
        let records = crate::json::end_capture();
        let code = match joined? {
            Ok(code) => code,
            Err(panic) => {
                let msg = panic
                    .downcast_ref::<&str>()
                    .map(|s| (*s).to_owned())
                    .or_else(|| panic.downcast_ref::<String>().cloned())
                    .unwrap_or_else(|| "a panic".to_owned());
                return Err(Error::Internal(msg));
            }
        };
        let _ = code;
        let mut diagnostics = Vec::new();
        let mut finished = None;
        for r in &records {
            let Ok(v) = serde_json::from_str::<serde_json::Value>(r) else {
                continue;
            };
            match v["type"].as_str() {
                Some("diagnostic") => {
                    let mut d = diagnostic(&v);
                    // The build's own files by their names.
                    if let Some(f) = &d.file
                        && let Ok(rel) = Path::new(f).strip_prefix(dir)
                    {
                        d.file = Some(rel.to_string_lossy().into_owned());
                    }
                    diagnostics.push(d);
                }
                Some("finished") => finished = Some(v),
                _ => {}
            }
        }
        let log_path = dir.join(format!("{job}.log"));
        let log = std::fs::read(&log_path)
            .map(|b| String::from_utf8_lossy(&b).into_owned())
            .unwrap_or_default();
        let finished = finished.unwrap_or_default();
        let output = finished["output"].as_str().map(str::to_owned);
        let pdf = output
            .filter(|o| o.ends_with(".pdf"))
            .and_then(|o| std::fs::read(dir.join(o)).ok());
        let Some(pdf) = pdf else {
            return Err(Error::Failed { diagnostics, log });
        };
        Ok(Document {
            pdf,
            pages: finished["pages"].as_u64().unwrap_or(0) as u32,
            passes: finished["passes"].as_u64().unwrap_or(1) as u32,
            seconds: finished["seconds"].as_f64().unwrap_or(0.0),
            log,
            diagnostics,
            rebuild: (self.clone(), source.clone()),
            marked: OnceLock::new(),
        })
    }
}

/// Puts the current directory back when dropped.
struct CwdGuard(Option<PathBuf>);

impl Drop for CwdGuard {
    fn drop(&mut self) {
        if let Some(d) = &self.0 {
            let _ = std::env::set_current_dir(d);
        }
    }
}

fn io(p: &Path, e: &std::io::Error) -> Error {
    Error::Io(format!("{}: {e}", p.display()))
}

/// A new, empty temporary directory for a build.
fn temp_dir() -> Result<PathBuf, Error> {
    static COUNT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let n = COUNT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let d = std::env::temp_dir().join(format!("retex-{}-{n}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).map_err(|e| io(&d, &e))?;
    std::path::absolute(&d).map_err(|e| io(&d, &e))
}

/// A `diagnostic` record (see [`crate::json`]) as a [`Diagnostic`].
fn diagnostic(v: &serde_json::Value) -> Diagnostic {
    let strs = |k: &str| -> Vec<String> {
        v[k].as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|s| s.as_str().map(str::to_owned))
                    .collect()
            })
            .unwrap_or_default()
    };
    let opt = |k: &str| v[k].as_str().map(str::to_owned);
    let num = |k: &str| v[k].as_u64().map(|n| n as u32);
    Diagnostic {
        severity: match v["severity"].as_str() {
            Some("error") => Severity::Error,
            Some("warning") => Severity::Warning,
            Some("hint") => Severity::Hint,
            _ => Severity::Note,
        },
        message: opt("message").unwrap_or_default(),
        origin: opt("origin"),
        file: opt("file"),
        line: num("line"),
        column: num("column"),
        source: opt("source"),
        notes: strs("notes"),
        help: strs("help"),
    }
}

impl Document {
    /// The PDF file.
    pub fn pdf(&self) -> &[u8] {
        &self.pdf
    }

    /// The number of pages.
    pub fn pages(&self) -> u32 {
        self.pages
    }

    /// The number of passes the build ran.
    pub fn passes(&self) -> u32 {
        self.passes
    }

    /// How long the build took, in seconds.
    pub fn seconds(&self) -> f64 {
        self.seconds
    }

    /// The log file of the last pass (LuaTeX's).
    pub fn log(&self) -> &str {
        &self.log
    }

    /// What the build reported: errors, warnings, notes and hints.
    pub fn diagnostics(&self) -> &[Diagnostic] {
        &self.diagnostics
    }

    /// The errors the build reported (the PDF was written all the same).
    pub fn errors(&self) -> impl Iterator<Item = &Diagnostic> {
        self.diagnostics
            .iter()
            .filter(|d| d.severity == Severity::Error)
    }

    /// The document as one SVG document of all its pages, stacked.
    pub fn to_svg(&self) -> Result<String, Error> {
        let pdf = parse_pdf(&self.pdf)?;
        Ok(retex_svg::convert(&pdf).svg)
    }

    /// The document as an OpenDocument text document (`.odt`), its text
    /// flowing. The first conversion to ODT, ODP, HTML or Markdown builds
    /// the document again, with the marks of its structure.
    pub fn to_odt(&self) -> Result<Vec<u8>, Error> {
        Ok(self.convert(OutputFormat::Odt, "")?.0)
    }

    /// The document as an OpenDocument presentation (`.odp`), a slide per
    /// page.
    pub fn to_odp(&self) -> Result<Vec<u8>, Error> {
        Ok(self.convert(OutputFormat::Odp, "")?.0)
    }

    /// The document as one HTML file (fonts, pictures and images in it).
    pub fn to_html(&self) -> Result<String, Error> {
        let data = self.convert(OutputFormat::Html, "")?.0;
        Ok(String::from_utf8_lossy(&data).into_owned())
    }

    /// The document as Markdown, its pictures referred to as
    /// `<media>/<name>`.
    pub fn to_markdown(&self, media: &str) -> Result<Markdown, Error> {
        let (data, files) = self.convert(OutputFormat::Markdown, media)?;
        Ok(Markdown {
            text: String::from_utf8_lossy(&data).into_owned(),
            files,
        })
    }

    /// The marked PDF converted to `format`.
    fn convert(&self, format: OutputFormat, media: &str) -> Result<(Vec<u8>, Files), Error> {
        let marked = self
            .marked
            .get_or_init(|| {
                let (retex, source) = &self.rebuild;
                retex.build(source, true).map(|d| d.pdf)
            })
            .clone()?;
        let pdf = parse_pdf(&marked)?;
        let doc_dir = match &self.rebuild {
            (r, _) if r.working_dir.is_some() => r.working_dir.clone().unwrap_or_default(),
            (_, Source::File(p)) => p.parent().map(Path::to_path_buf).unwrap_or_default(),
            _ => PathBuf::new(),
        };
        let (data, files, _warnings) = crate::convert_odf(&pdf, format, &doc_dir, media);
        Ok((data, files))
    }
}

fn parse_pdf(data: &[u8]) -> Result<retex_image::pdf::PdfFile, Error> {
    retex_image::pdf::PdfFile::parse(data).map_err(|e| Error::Internal(format!("PDF: {e}")))
}
