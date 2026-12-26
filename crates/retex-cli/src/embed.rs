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
use std::sync::{Arc, Mutex, OnceLock};

use crate::cmdline::{self, OutputFormat};
use crate::options::BuildOptions;

/// Builds run one at a time (see the module's documentation).
static BUILD: Mutex<()> = Mutex::new(());

/// A retex configuration, which compiles documents ([`Retex::compile`],
/// [`Retex::compile_file`]).
///
/// The options are set by methods that take and return the value; a
/// configuration is cheap to clone and compiles any number of
/// documents. The guide's chapter [`compiling`](crate::guide::compiling)
/// describes them.
///
/// ```no_run
/// use retex::Retex;
///
/// let tex = Retex::new().passes(3).synctex(true);
/// let doc = tex.compile_file("paper.tex")?;
/// std::fs::write("paper.pdf", doc.pdf())?;
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, Default)]
pub struct Retex {
    /// The options that a worker's build has too.
    pub(crate) options: BuildOptions,
    accessible: bool,
    working_dir: Option<PathBuf>,
    job_name: Option<String>,
    files: Vec<(String, Vec<u8>)>,
    keep_files: Option<PathBuf>,
    progress: Option<ProgressFn>,
    cancel: Option<CancelToken>,
    timeout: Option<std::time::Duration>,
    texlive: Option<u16>,
    downloads: crate::Downloads,
    bundle: Option<PathBuf>,
}

/// Cancels a build ([`Retex::cancel_token`]) from another thread: the
/// build stops at the next check (TeX checks at the end of each macro),
/// between passes, and before BibTeX, biber and makeindex. Lua code is
/// checked every 2^22 instructions. A token stays cancelled: every later
/// build given it stops at once.
///
/// ```no_run
/// let token = retex::CancelToken::new();
/// let stop = token.clone();
/// std::thread::spawn(move || {
///     std::thread::sleep(std::time::Duration::from_secs(5));
///     stop.cancel();
/// });
/// let outcome = retex::Retex::new().cancel_token(token).compile_file_outcome("long.tex");
/// assert!(outcome.cancelled || outcome.result.is_ok());
/// ```
#[derive(Clone, Debug, Default)]
pub struct CancelToken(Arc<std::sync::atomic::AtomicBool>);

impl CancelToken {
    /// A token not yet cancelled.
    pub fn new() -> CancelToken {
        CancelToken::default()
    }

    /// Cancels the builds given this token.
    pub fn cancel(&self) {
        self.0.store(true, std::sync::atomic::Ordering::Relaxed);
    }

    /// Whether [`cancel`](Self::cancel) was called.
    pub fn is_cancelled(&self) -> bool {
        self.0.load(std::sync::atomic::Ordering::Relaxed)
    }
}

/// What `\write18`, Lua's `os.execute` and `io.popen` may run
/// ([`Retex::shell`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum ShellEscape {
    /// Nothing (`--no-shell-escape`).
    Off,
    /// Only the commands retex answers itself, without starting a
    /// program: minted's `latexminted`, `makeindex`, minted 2's
    /// `pygmentize` (`--shell-in-process`). Documents see the restricted
    /// mode (`\pdfshellescape` and `status.shell_escape` are 2), so
    /// minted works; any other command is refused. The default.
    #[default]
    InProcess,
    /// TeX Live's restricted list (`shell_escape_commands` of
    /// `texmf.cnf`), as `retex doc.tex` has it (`--shell-restricted`):
    /// the programs on the list that retex does not answer itself
    /// (`repstopdf`, `extractbb`, `bibtex`, ...) run.
    Restricted,
    /// Any program (`--shell-escape`).
    On,
}

impl ShellEscape {
    /// The command-line option.
    pub(crate) fn option(self) -> &'static str {
        match self {
            ShellEscape::Off => "--no-shell-escape",
            ShellEscape::InProcess => "--shell-in-process",
            ShellEscape::Restricted => "--shell-restricted",
            ShellEscape::On => "--shell-escape",
        }
    }

    /// The name in a worker's build request (`"shell"`).
    pub(crate) fn name(self) -> &'static str {
        match self {
            ShellEscape::Off => "off",
            ShellEscape::InProcess => "in-process",
            ShellEscape::Restricted => "restricted",
            ShellEscape::On => "on",
        }
    }

    /// The mode named `name` ([`ShellEscape::name`]).
    pub(crate) fn from_name(name: &str) -> Option<ShellEscape> {
        Some(match name {
            "off" => ShellEscape::Off,
            "in-process" => ShellEscape::InProcess,
            "restricted" => ShellEscape::Restricted,
            "on" => ShellEscape::On,
            _ => return None,
        })
    }
}

/// The engine a build is like ([`Retex::identity`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum Identity {
    /// retex chooses from the document: pdflatex's mode for a document
    /// written for pdflatex, lualatex's otherwise, with retex's own
    /// messages and log.
    #[default]
    Auto,
    /// LuaTeX's identity, output and log (`--compat=lualatex`).
    LuaLatex,
    /// pdfTeX's identity, output and log (`--compat=pdflatex`).
    PdfLatex,
}

/// How far a build is, for [`Retex::on_progress`].
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Progress {
    /// A pass starts: its number, from 1, and why it runs (the files
    /// that changed), `None` for the first.
    Pass {
        /// The pass, from 1.
        n: u32,
        /// Why it runs.
        reason: Option<String>,
    },
    /// Pages shipped so far in this pass, and the pages of the last
    /// pass, if there was one.
    Pages {
        /// Pages shipped in this pass.
        shipped: u32,
        /// Pages of the last pass.
        expected: Option<u32>,
    },
    /// A file is read, before the first page of a pass.
    File {
        /// Its name.
        name: String,
    },
    /// A step between passes: `running biber`, `running makeindex`.
    Step {
        /// What runs.
        what: String,
    },
    /// The PDF of a pass that is not the last, complete: a draft to show
    /// while the next passes run (its references may be undefined).
    Draft {
        /// The pass that wrote it, from 1.
        pass: u32,
        /// The PDF file.
        pdf: Vec<u8>,
    },
}

/// The progress callback, shared by the clones of a [`Retex`].
#[derive(Clone)]
struct ProgressFn(Arc<Mutex<dyn FnMut(Progress) + Send>>);

impl std::fmt::Debug for ProgressFn {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ProgressFn")
    }
}

/// What a build wrote besides the PDF: its SyncTeX data, the `symbols`
/// record and the other files of its build directory. A failed build
/// has them too ([`Retex::compile_outcome`]).
#[derive(Clone, Debug, Default)]
pub struct Outputs {
    pub(crate) synctex: Option<Vec<u8>>,
    pub(crate) symbols: Option<serde_json::Value>,
    pub(crate) written: Files,
    pub(crate) pdfx: Option<Vec<u8>>,
    pub(crate) print_checks: Vec<PrintCheck>,
    pub(crate) pdfx_rules: Vec<PdfxRule>,
    pub(crate) checks: Vec<Check>,
}

/// A PDF/X variant for [`Retex::pdfx`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum PdfX {
    /// PDF/X-4: ICC-based colour and live transparency.
    X4,
    /// PDF/X-1a: CMYK only, transparency flattened.
    X1a,
}

/// A finding of the print checks of a PDF/X ([`Document::print_checks`]),
/// as GWG 2022 has them.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct PrintCheck {
    /// The check (`low-resolution`, `ink-coverage`, `hairline`,
    /// `near-trim`, `no-bleed`, ...).
    pub kind: String,
    /// The check in words, with its limit (`images of 150 ppi or more`).
    pub title: String,
    /// A warning, or a note (images of more resolution than needed).
    pub severity: Severity,
    /// The page, from 0.
    pub page: u32,
    /// The worst object's box, in PDF points from the page's top left
    /// corner (as SyncTeX's rectangles), on the page as designed.
    pub area: crate::synctex::Rect,
    /// How many objects (for `no-bleed`, places along the edges).
    pub count: u32,
    /// The worst value: pixels per inch, total ink (1.0 is 100 %), a text
    /// size or line width in points, a distance to the trim in points.
    pub value: f64,
    /// The limit the value was compared with, in the same unit.
    pub limit: Option<f64>,
    /// More about the worst object (a font's name, the edges).
    pub detail: Option<String>,
    /// The source place, when retex found it (an image's
    /// `\includegraphics`, a text's line).
    pub file: Option<String>,
    /// The line in `file`.
    pub line: Option<u32>,
    /// The image file, for images.
    pub image: Option<String>,
}

/// A rule of the PDF/X standard and its problems (none: met).
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct PdfxRule {
    /// The rule in words (`fonts embedded`).
    pub rule: String,
    /// What breaks it in the file; empty when the PDF/X meets it.
    pub problems: Vec<String>,
}

/// The part of the list of checks a [`Check`] belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum CheckSection {
    /// The rules of the PDF/X standard (ISO 15930).
    Standard,
    /// The print checks of a PDF/X (GWG 2022).
    Print,
    /// The accessibility of a tagged PDF (PDF/UA).
    Accessibility,
}

/// The result of a [`Check`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum CheckStatus {
    /// The check found nothing.
    Passed,
    /// Its findings are notes.
    Note,
    /// Its worst finding is a warning.
    Warning,
    /// Its worst finding is an error.
    Error,
    /// The check could not run ([`Check::reason`] says why): the PDF
    /// could not be read, or it is not tagged.
    NotRun,
}

/// A check of a PDF/X or of a tagged PDF and its result: the list that
/// `retex check --verbose` and a build with `--verbose` print, passed
/// checks included ([`Outputs::checks`]).
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct Check {
    /// Its part of the list.
    pub section: CheckSection,
    /// Its stable name: a rule of the standard (`fonts`,
    /// `output-intent`), a print check (`low-resolution`, as
    /// [`PrintCheck::kind`]), an accessibility check (`tagged`,
    /// `language`, `title`, `image-alt-text`, `tikz-alt-text`, `mathml`,
    /// `tagging`).
    pub id: String,
    /// The check in words, as the list shows it.
    pub title: String,
    /// What it found.
    pub status: CheckStatus,
    /// Why it did not run, for [`CheckStatus::NotRun`].
    pub reason: Option<String>,
    /// Its findings, as the build reports them among its diagnostics.
    pub findings: Vec<Diagnostic>,
    /// For a print check: its findings on the pages, with their areas.
    pub print_checks: Vec<PrintCheck>,
}

impl Check {
    /// The check of a `check` record; `dir`: the build's directory, of
    /// which the findings' files are named relative to it.
    pub(crate) fn from_record(
        v: &serde_json::Value,
        print_checks: &[PrintCheck],
        dir: &Path,
    ) -> Option<Check> {
        let id = v["check"].as_str()?.to_owned();
        let section = match v["section"].as_str()? {
            "standard" => CheckSection::Standard,
            "print" => CheckSection::Print,
            "accessibility" => CheckSection::Accessibility,
            _ => return None,
        };
        let status = match v["status"].as_str()? {
            "passed" => CheckStatus::Passed,
            "note" => CheckStatus::Note,
            "warning" => CheckStatus::Warning,
            "error" => CheckStatus::Error,
            _ => CheckStatus::NotRun,
        };
        let findings = v["findings"]
            .as_array()
            .map(|a| {
                a.iter()
                    .map(|f| {
                        let mut d = diagnostic(f);
                        if let Some(f) = &d.file
                            && let Ok(rel) = Path::new(f).strip_prefix(dir)
                        {
                            d.file = Some(rel.to_string_lossy().into_owned());
                        }
                        d
                    })
                    .collect()
            })
            .unwrap_or_default();
        let print_checks = if section == CheckSection::Print {
            print_checks
                .iter()
                .filter(|p| p.kind == id)
                .cloned()
                .collect()
        } else {
            Vec::new()
        };
        Some(Check {
            section,
            title: v["title"].as_str().unwrap_or("").to_owned(),
            status,
            reason: v["reason"].as_str().map(str::to_owned),
            findings,
            print_checks,
            id,
        })
    }

    /// The checks of a build's records, in their order.
    pub(crate) fn from_records<'a>(
        records: impl Iterator<Item = &'a serde_json::Value>,
        print_checks: &[PrintCheck],
        dir: &Path,
    ) -> Vec<Check> {
        records
            .filter(|v| v["type"] == "check")
            .filter_map(|v| Check::from_record(v, print_checks, dir))
            .collect()
    }
}

impl PrintCheck {
    /// The check of a `print_check` record.
    pub(crate) fn from_record(v: &serde_json::Value) -> Option<PrintCheck> {
        let a = &v["area"];
        let f = |k: &str| a[k].as_f64().unwrap_or(0.0) as f32;
        Some(PrintCheck {
            kind: v["kind"].as_str()?.to_owned(),
            title: v["title"].as_str().unwrap_or("").to_owned(),
            severity: match v["severity"].as_str() {
                Some("error") => Severity::Error,
                Some("warning") => Severity::Warning,
                _ => Severity::Note,
            },
            page: (v["page"].as_u64()?.saturating_sub(1)) as u32,
            area: crate::synctex::Rect {
                x: f("x"),
                y: f("y"),
                width: f("width"),
                height: f("height"),
            },
            count: v["count"].as_u64().unwrap_or(0) as u32,
            value: v["value"].as_f64().unwrap_or(0.0),
            limit: v["limit"].as_f64(),
            detail: v["detail"].as_str().map(str::to_owned),
            file: v["file"].as_str().map(str::to_owned),
            line: v["line"].as_u64().map(|l| l as u32),
            image: v["image"].as_str().map(str::to_owned),
        })
    }
}

impl PdfxRule {
    /// The rules of a `pdfx` record.
    pub(crate) fn from_record(v: &serde_json::Value) -> Vec<PdfxRule> {
        v["rules"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|r| {
                        Some(PdfxRule {
                            rule: r["rule"].as_str()?.to_owned(),
                            problems: r["problems"]
                                .as_array()
                                .map(|p| {
                                    p.iter()
                                        .filter_map(|x| x.as_str().map(str::to_owned))
                                        .collect()
                                })
                                .unwrap_or_default(),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default()
    }
}

impl Outputs {
    /// The PDF/X, when asked for ([`Retex::pdfx`]).
    pub fn pdfx(&self) -> Option<&[u8]> {
        self.pdfx.as_deref()
    }

    /// The print checks of the PDF/X.
    pub fn print_checks(&self) -> &[PrintCheck] {
        &self.print_checks
    }

    /// The rules of the PDF/X standard and their problems.
    pub fn pdfx_rules(&self) -> &[PdfxRule] {
        &self.pdfx_rules
    }

    /// Every check of the PDF/X (the rules of the standard, the print
    /// checks) and of a tagged PDF (its accessibility), with its result,
    /// passed checks and checks that could not run included; empty when
    /// the build made neither.
    pub fn checks(&self) -> &[Check] {
        &self.checks
    }

    /// The SyncTeX data (uncompressed), when asked for
    /// ([`Retex::synctex`]).
    pub fn synctex(&self) -> Option<&[u8]> {
        self.synctex.as_deref()
    }

    /// The `symbols` record (the document's labels, citations, sections
    /// and commands, as the language server reads it), when asked for
    /// ([`Retex::symbols`]).
    pub fn symbols(&self) -> Option<&serde_json::Value> {
        self.symbols.as_ref()
    }

    /// The files the build wrote or updated in its build directory
    /// (`.aux`, `.toc`, `.bbl`, `.ind`, ...), by name relative to it; not
    /// the PDF, the SyncTeX file or the log.
    pub fn written(&self) -> &[(String, Vec<u8>)] {
        &self.written
    }
}

/// The result of a build and what it wrote, whether it succeeded or not
/// ([`Retex::compile_outcome`], [`Retex::compile_file_outcome`]).
#[derive(Debug)]
#[non_exhaustive]
pub struct Outcome {
    /// The document, or why there is none.
    pub result: Result<Document, Error>,
    /// What the build wrote besides the PDF.
    pub outputs: Arc<Outputs>,
    /// Whether the build was cancelled ([`Retex::cancel_token`], or its
    /// time limit).
    pub cancelled: bool,
    /// Whether the build was cancelled because it ran longer than its
    /// time limit ([`Retex::timeout`]).
    pub timed_out: bool,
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
    outputs: Arc<Outputs>,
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

/// How [`Document::page_to_svg_with`] and [`Document::pages_to_svg_with`]
/// write their SVG documents.
///
/// Every id an SVG document defines (its clip paths, glyph outlines,
/// gradients, ...) starts with the page's number, `p1-` for the first
/// page, so the pages of one document never define the same id. SVG
/// documents of different builds placed inline in one HTML page (a
/// formula per build, say) need a prefix of their own each:
///
/// ```
/// let options = retex::SvgOptions::new().id_prefix("eq7-");
/// # let _ = options;
/// ```
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SvgOptions {
    id_prefix: String,
}

impl SvgOptions {
    /// No prefix before the pages' own (`p1-`, `p2-`, ...).
    pub fn new() -> SvgOptions {
        SvgOptions::default()
    }

    /// The start of every id, before the page's number. Characters that
    /// an XML name cannot hold become `_`, and a prefix that does not
    /// start with a letter or `_` gets a `_` in front, so `"7 eq"`
    /// becomes `_7_eq`.
    pub fn id_prefix(mut self, prefix: impl Into<String>) -> SvgOptions {
        let prefix: String = prefix
            .into()
            .chars()
            .map(|c| {
                if c.is_alphanumeric() || matches!(c, '-' | '_' | '.') {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        self.id_prefix = match prefix.chars().next() {
            Some(c) if !(c.is_alphabetic() || c == '_') => format!("_{prefix}"),
            _ => prefix,
        };
        self
    }

    /// The ids' start on page `page` (from 1).
    fn page_prefix(&self, page: u32) -> String {
        format!("{}p{page}-", self.id_prefix)
    }
}

/// How much of a document's look HTML and EPUB keep.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layout {
    /// The structure, with a short style sheet: the reader's fonts and
    /// sizes, no drop capitals, few classes, named after their purpose.
    Simple,
    /// The document's fonts, sizes, spaces and colours.
    Accurate,
}

/// How [`Document::to_html_with`] and [`Document::to_epub_with`] write a
/// document.
///
/// ```
/// let options = retex::WebOptions::new()
///     .layout(retex::Layout::Simple)
///     .css("p { line-height: 1.5 }");
/// # let _ = options;
/// ```
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WebOptions {
    layout: Option<Layout>,
    css: Option<String>,
}

impl WebOptions {
    /// The default options: [`Layout::Accurate`] for HTML,
    /// [`Layout::Simple`] for EPUB, no other style sheet.
    pub fn new() -> WebOptions {
        WebOptions::default()
    }

    /// How much of the document's look is kept.
    pub fn layout(mut self, layout: Layout) -> WebOptions {
        self.layout = Some(layout);
        self
    }

    /// The text of a style sheet to add after retex's own.
    pub fn css(mut self, css: impl Into<String>) -> WebOptions {
        self.css = Some(css.into());
        self
    }

    /// The options of the two writers.
    fn writers(&self) -> (retex_odf::HtmlOptions, retex_odf::EpubOptions) {
        let mut html = retex_odf::HtmlOptions::default();
        let mut epub = retex_odf::EpubOptions::default();
        if let Some(layout) = self.layout {
            let layout = match layout {
                Layout::Simple => retex_odf::Layout::Simple,
                Layout::Accurate => retex_odf::Layout::Accurate,
            };
            (html.layout, epub.layout) = (layout, layout);
        }
        (html.css, epub.css) = (self.css.clone(), self.css.clone());
        (html, epub)
    }
}

/// How [`Document::render_with`] draws a page: at what resolution, on
/// what background, cropped or not.
///
/// ```
/// let options = retex::RenderOptions::new().dpi(300.0).transparent(true).crop(true);
/// # let _ = options;
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RenderOptions {
    dpi: f64,
    transparent: bool,
    crop: bool,
}

impl Default for RenderOptions {
    fn default() -> RenderOptions {
        RenderOptions {
            dpi: 150.0,
            transparent: false,
            crop: false,
        }
    }
}

impl RenderOptions {
    /// The default options: 150 dots per inch, on white, the whole page.
    pub fn new() -> RenderOptions {
        RenderOptions::default()
    }

    /// The resolution, in dots (pixels) per inch (default 150): a page of
    /// `w` points is `w * dpi / 72` pixels wide, rounded up (as
    /// `pdftoppm` does).
    pub fn dpi(mut self, dpi: f64) -> RenderOptions {
        self.dpi = dpi;
        self
    }

    /// Whether what the page does not paint stays transparent (default:
    /// no, the page is on white).
    pub fn transparent(mut self, on: bool) -> RenderOptions {
        self.transparent = on;
        self
    }

    /// Whether the image is cut down to what the page paints (anything
    /// but white), with a margin of 2 points: for a formula or a picture
    /// alone on its page (default: no). A page that paints nothing gives
    /// one pixel of background. Page numbers count as ink: for formulas,
    /// use `\pagestyle{empty}` or the `standalone` class.
    pub fn crop(mut self, on: bool) -> RenderOptions {
        self.crop = on;
        self
    }
}

/// A rendered page ([`Document::render`]): `width` × `height` pixels, row
/// by row from the top left corner, 4 bytes each (red, green, blue,
/// alpha; sRGB, alpha not premultiplied).
#[derive(Clone, PartialEq, Eq)]
pub struct Image {
    /// The width, in pixels.
    pub width: u32,
    /// The height, in pixels.
    pub height: u32,
    /// The pixels, `4 * width * height` bytes.
    pub rgba: Vec<u8>,
}

impl std::fmt::Debug for Image {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Image({}×{})", self.width, self.height)
    }
}

impl Image {
    /// The pixels on white, 3 bytes each (red, green, blue).
    pub fn rgb(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.rgba.len() / 4 * 3);
        for px in self.rgba.chunks_exact(4) {
            let a = u32::from(px[3]);
            for &c in &px[..3] {
                // c·a + 255·(255 − a), over 255, rounded.
                let v = u32::from(c) * a + 255 * (255 - a);
                out.push(((v + 127) / 255) as u8);
            }
        }
        out
    }

    /// The image as a PNG file (RGB if it is opaque, RGBA otherwise).
    ///
    /// # Errors
    ///
    /// [`Error::Internal`] if the PNG encoder fails (an image whose
    /// `rgba` does not have `4 * width * height` bytes).
    pub fn to_png(&self) -> Result<Vec<u8>, Error> {
        let opaque = self.rgba.chunks_exact(4).all(|px| px[3] == 255);
        let mut out = Vec::new();
        let mut enc = png::Encoder::new(&mut out, self.width, self.height);
        enc.set_depth(png::BitDepth::Eight);
        enc.set_compression(png::Compression::Fast);
        let rgb;
        let data: &[u8] = if opaque {
            enc.set_color(png::ColorType::Rgb);
            rgb = self.rgb();
            &rgb
        } else {
            enc.set_color(png::ColorType::Rgba);
            &self.rgba
        };
        let png_error = |e: png::EncodingError| Error::Internal(format!("PNG: {e}"));
        let mut w = enc.write_header().map_err(png_error)?;
        w.write_image_data(data).map_err(png_error)?;
        w.finish().map_err(png_error)?;
        Ok(out)
    }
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
    /// The column after the marked span, from 1.
    pub end_column: Option<u32>,
    /// Edits that fix it, on its line.
    pub fixes: Vec<Fix>,
}

/// An edit that fixes a [`Diagnostic`], on its line: the characters from
/// `column` to before `end_column` (from 1) become `replacement`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fix {
    /// The first column replaced, from 1.
    pub column: u32,
    /// The column after the last one replaced (`column` to insert).
    pub end_column: u32,
    /// The new text.
    pub replacement: String,
    /// What it does, in a few words for a menu (`Use \textbf`), when
    /// retex says.
    pub title: Option<String>,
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
    /// A page that the document does not have was asked for.
    NoSuchPage {
        /// The page asked for, from 0.
        page: u32,
        /// The number of pages.
        pages: u32,
    },
    /// An argument out of its range (a resolution, an image too large).
    InvalidArgument(String),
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
            Error::NoSuchPage { page, pages } => write!(
                f,
                "no page {page}: the document has {pages} page{} (numbered from 0)",
                if *pages == 1 { "" } else { "s" }
            ),
            Error::InvalidArgument(e) => write!(f, "{e}"),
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

    /// The TeX Live year, as `--tl` gives it to the program: a year other
    /// than the installed TeX Live's is taken from a bundle of that year
    /// or from retex's own tree, made by downloading packages. Without
    /// it, the year comes from `RETEX_TL`, the configuration file, the
    /// installed TeX Live or the bundle found, as for the program.
    ///
    /// The TeX Live of a process is chosen at its first build, from
    /// that build's [`texlive`](Self::texlive),
    /// [`downloads`](Self::downloads) and [`bundle`](Self::bundle);
    /// a later build with other values fails with
    /// [`Error::InvalidArgument`]. The guide's chapter
    /// [`texlive`](crate::guide::texlive) describes the choice.
    pub fn texlive(mut self, year: u16) -> Retex {
        self.texlive = Some(year);
        self
    }

    /// Whether files the TeX Live in use lacks are downloaded, with their
    /// TeX Live packages, into retex's tree of the year. The default,
    /// [`Downloads::Settings`](crate::Downloads::Settings), follows
    /// `packages.download` and `RETEX_OFFLINE` and downloads without
    /// asking, as the program does without a terminal.
    pub fn downloads(mut self, downloads: crate::Downloads) -> Retex {
        self.downloads = downloads;
        self
    }

    /// A bundle of TeX Live packages to use first: an archive
    /// `retex-NAME-YEAR.tar.xz` (made by `retex bundle`) or its
    /// extracted tree. An archive is extracted once into retex's cache.
    /// The bundle is used when no TeX Live of its year is installed, or
    /// after the installed TeX Live of its year; otherwise it is not
    /// (see [`texlive`](Self::texlive)).
    pub fn bundle(mut self, path: impl Into<PathBuf>) -> Retex {
        self.bundle = Some(path.into());
        self
    }

    /// At most `n` passes (default 5; 1 runs TeX once, as `lualatex`; 0
    /// counts as 1). A build reruns TeX while the auxiliary files change,
    /// and runs BibTeX, biber and makeindex between passes as needed.
    pub fn passes(mut self, n: u32) -> Retex {
        self.options.passes = Some(n.max(1));
        self
    }

    /// Whether `\write18` runs any program (`true`, [`ShellEscape::On`])
    /// or none (`false`, [`ShellEscape::Off`]). Without it, or
    /// [`Retex::shell`], a build runs only the commands retex answers
    /// itself ([`ShellEscape::InProcess`]), so that minted works.
    pub fn shell_escape(mut self, on: bool) -> Retex {
        self.options.shell = if on {
            ShellEscape::On
        } else {
            ShellEscape::Off
        };
        self
    }

    /// What the shell escape may run (default:
    /// [`ShellEscape::InProcess`]). A [`Worker`](crate::Worker) with a
    /// sandbox runs at most the commands retex answers itself.
    pub fn shell(mut self, mode: ShellEscape) -> Retex {
        self.options.shell = mode;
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
    ///
    /// The build sets the process's current directory to it while it
    /// runs (see the guide's [`threads`](crate::guide::threads)).
    ///
    /// ```no_run
    /// let doc = retex::Retex::new()
    ///     .working_dir("/home/me/notes")
    ///     .compile(r"\documentclass{article}\begin{document}\input{today}\end{document}")?;
    /// # let _ = doc;
    /// # Ok::<(), retex::Error>(())
    /// ```
    pub fn working_dir(mut self, dir: impl Into<PathBuf>) -> Retex {
        self.working_dir = Some(dir.into());
        self
    }

    /// TeX's search path for this build, in kpathsea's syntax, as
    /// `TEXINPUTS` gives it on the command line (`--texinputs`): `//`
    /// after a folder searches its subfolders, and an empty entry (a
    /// leading, trailing or doubled `:`, `;` on Windows) stands for the
    /// default path. It takes the place of the process's `TEXINPUTS` for
    /// this build only; the formats in retex's cache are built without
    /// it. Relative folders are relative to the working directory (the
    /// document's).
    ///
    /// ```no_run
    /// // A Beamer theme kept in the project's style/ folder.
    /// let doc = retex::Retex::new().texinputs("./style//:").compile_file("talk.tex")?;
    /// # let _ = doc;
    /// # Ok::<(), retex::Error>(())
    /// ```
    ///
    /// The project's `latexmkrc` can give the same folders with
    /// `ensure_path('TEXINPUTS', './style//');`, which retex reads too
    /// (also through a [`crate::Worker`]).
    pub fn texinputs(mut self, path: impl Into<String>) -> Retex {
        self.options.texinputs = Some(path.into());
        self
    }

    /// The job name (default: `document`, or the file's name): the name of
    /// the auxiliary files, as `\jobname` sees it.
    pub fn job_name(mut self, name: impl Into<String>) -> Retex {
        self.job_name = Some(name.into());
        self
    }

    /// A file the document reads (a picture, a `.bib` file, a package),
    /// put in the build's directory under `name` before the build. The
    /// name is relative and may contain directories, which are made.
    ///
    /// ```no_run
    /// let doc = retex::Retex::new()
    ///     .file("logo.png", std::fs::read("logo.png")?)
    ///     .file("macros.sty", "\\ProvidesPackage{macros}\n\\newcommand\\R{\\mathbb{R}}\n")
    ///     .compile(
    ///         r"\documentclass{article}\usepackage{graphicx,amssymb,macros}
    /// \begin{document}\includegraphics{logo.png} $x\in\R$\end{document}",
    ///     )?;
    /// # let _ = doc;
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn file(mut self, name: impl Into<String>, data: impl Into<Vec<u8>>) -> Retex {
        self.files.push((name.into(), data.into()));
        self
    }

    /// Keeps the build's files (auxiliary files, log, PDF) in `dir`
    /// instead of a temporary directory that is removed. The directory
    /// is made if needed.
    pub fn keep_files(mut self, dir: impl Into<PathBuf>) -> Retex {
        self.keep_files = Some(dir.into());
        self
    }

    /// Writes SyncTeX data ([`Document::synctex`]; default: no), read
    /// with [`retex::synctex`](crate::synctex).
    pub fn synctex(mut self, on: bool) -> Retex {
        self.options.synctex = on;
        self
    }

    /// Makes the `symbols` record of the language server
    /// ([`Document::symbols`]; default: no).
    pub fn symbols(mut self, on: bool) -> Retex {
        self.options.symbols = on;
        self
    }

    /// The engine the build is like (default: [`Identity::Auto`]).
    pub fn identity(mut self, identity: Identity) -> Retex {
        self.options.identity = identity;
        self
    }

    /// Stops at the first error (`-halt-on-error`; default: no).
    pub fn halt_on_error(mut self, on: bool) -> Retex {
        self.options.halt_on_error = on;
        self
    }

    /// Draws images as framed boxes with their names (graphicx's `draft`
    /// option, given before the document; default: no). Unlike
    /// `-draftmode`, a PDF is written.
    pub fn draft_images(mut self, on: bool) -> Retex {
        self.options.draft_images = on;
        self
    }

    /// Calls `f` as the build goes on, on the build's thread: when a pass
    /// starts and between passes at once, for pages and files at most
    /// every 100 ms. `f` should not block (a host with a user interface
    /// sends the value on a channel). The function is shared by the
    /// clones of this value, and by the [`Document`]s it builds, which
    /// keep their options for the conversions that build them again.
    ///
    /// ```no_run
    /// use retex::Progress;
    ///
    /// let doc = retex::Retex::new()
    ///     .on_progress(|p| match p {
    ///         Progress::Pass { n, reason } => eprintln!("pass {n} {reason:?}"),
    ///         Progress::Pages { shipped, .. } => eprintln!("{shipped} pages"),
    ///         _ => {}
    ///     })
    ///     .compile_file("thesis.tex")?;
    /// # let _ = doc;
    /// # Ok::<(), retex::Error>(())
    /// ```
    pub fn on_progress(mut self, f: impl FnMut(Progress) + Send + 'static) -> Retex {
        self.progress = Some(ProgressFn(Arc::new(Mutex::new(f))));
        self
    }

    /// Builds with `token`, which can cancel them from another thread
    /// ([`Outcome::cancelled`]; a cancelled build without a PDF is
    /// [`Error::Failed`] for [`compile`](Self::compile)).
    pub fn cancel_token(mut self, token: CancelToken) -> Retex {
        self.cancel = Some(token);
        self
    }

    /// Cancels a build that runs longer than `limit`, wall-clock time
    /// from its start (every pass, BibTeX, biber and makeindex, and the
    /// format when it is built): it stops as with a
    /// [`cancel_token`](Self::cancel_token), its outcome is
    /// [`Outcome::timed_out`], and its diagnostics end with an error that
    /// says so. Its log goes up to where it stopped. There is no limit by
    /// default (and none with `Duration::MAX`); a worker build
    /// ([`BuildRequest`](crate::BuildRequest)) takes it too.
    ///
    /// ```no_run
    /// use std::time::Duration;
    ///
    /// let outcome = retex::Retex::new()
    ///     .timeout(Duration::from_secs(30))
    ///     .compile_file_outcome("paper.tex");
    /// if outcome.timed_out {
    ///     eprintln!("paper.tex took more than 30 seconds");
    /// }
    /// ```
    pub fn timeout(mut self, limit: std::time::Duration) -> Retex {
        self.timeout = Some(limit);
        self
    }

    /// The time limit ([`timeout`](Self::timeout)).
    pub(crate) fn time_limit(&self) -> Option<std::time::Duration> {
        self.timeout
    }

    /// Starts a build of the document `source` on a thread of its own and
    /// returns at once, as [`crate::Worker::build`] does: the handle
    /// gives the build's progress, cancels it and waits for its
    /// [`Outcome`]. The handle's progress replaces an `on_progress`
    /// callback, and its cancel a `cancel_token`, of these options.
    ///
    /// ```no_run
    /// let handle = retex::Retex::new().spawn(r"\documentclass{article}\begin{document}x\end{document}");
    /// let stop = handle.canceller(); // for another thread
    /// # let _ = &stop;
    /// let outcome = handle.wait();
    /// println!("{} pages", outcome.result?.pages());
    /// # Ok::<(), retex::Error>(())
    /// ```
    pub fn spawn(&self, source: &str) -> crate::BuildHandle {
        let source = source.to_owned();
        crate::BuildHandle::local(self.clone(), move |r| r.compile_outcome(&source))
    }

    /// Starts a build of the file `path` on a thread of its own, as
    /// [`Retex::spawn`] does.
    pub fn spawn_file(&self, path: impl AsRef<Path>) -> crate::BuildHandle {
        let path = path.as_ref().to_path_buf();
        crate::BuildHandle::local(self.clone(), move |r| r.compile_file_outcome(&path))
    }

    /// Also writes a PDF/X of `variant` for the press, beside the PDF for
    /// the screen, with its print checks ([`Document::pdfx`],
    /// [`Document::print_checks`]), as `-output-format=pdf,pdf-x4` does.
    ///
    /// ```no_run
    /// let doc = retex::Retex::new()
    ///     .pdfx(retex::PdfX::X4)
    ///     .bleed_mm(3.0)
    ///     .crop_marks(true)
    ///     .output_intent("FOGRA51")
    ///     .compile_file("poster.tex")?;
    /// std::fs::write("poster-print.pdf", doc.pdfx().unwrap_or_default())?;
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn pdfx(mut self, variant: PdfX) -> Retex {
        self.options.pdfx = Some(variant);
        self
    }

    /// The PDF/X's bleed, in millimetres (`--bleed`).
    pub fn bleed_mm(mut self, mm: f32) -> Retex {
        self.options.bleed_mm = Some(mm);
        self
    }

    /// Crop marks on the PDF/X's pages (`--crop-marks`).
    pub fn crop_marks(mut self, on: bool) -> Retex {
        self.options.crop_marks = on;
        self
    }

    /// The PDF/X's output intent: a registered printing condition
    /// (`FOGRA51`, `GRACoL`) or an ICC profile file (`--output-intent`).
    pub fn output_intent(mut self, intent: impl Into<String>) -> Retex {
        self.options.output_intent = Some(intent.into());
        self
    }

    /// Compiles the document `source`, the text of a `.tex` file, written
    /// as `document.tex` (or `<job>.tex`) into the build's directory.
    ///
    /// ```no_run
    /// let doc = retex::Retex::new()
    ///     .compile(r"\documentclass{article}\begin{document}Hello\end{document}")?;
    /// assert_eq!(doc.pages(), 1);
    /// # Ok::<(), retex::Error>(())
    /// ```
    ///
    /// # Errors
    ///
    /// [`Error::Failed`] when the build writes no PDF, with its
    /// diagnostics and log; [`Error::Io`] when the build's directory or
    /// the given files cannot be written; [`Error::Internal`] when
    /// retex itself fails. A document with errors that still writes a
    /// PDF is not an error: see [`Document::errors`].
    pub fn compile(&self, source: &str) -> Result<Document, Error> {
        self.compile_outcome(source).result
    }

    /// Compiles the document file `path`. Its directory is the build's
    /// current directory (unless [`Retex::working_dir`]), and its name
    /// the job name (unless [`Retex::job_name`]).
    ///
    /// # Errors
    ///
    /// As [`Retex::compile`], and [`Error::Io`] when `path` is not a
    /// file.
    pub fn compile_file(&self, path: impl AsRef<Path>) -> Result<Document, Error> {
        self.compile_file_outcome(path).result
    }

    /// [`compile`](Self::compile), with what the build wrote besides the
    /// PDF, also when it failed.
    pub fn compile_outcome(&self, source: &str) -> Outcome {
        self.build(&Source::Text(source.to_owned()), false)
    }

    /// Makes what the first build of a document would make before it
    /// typesets: the TeX tree (a bundle, or retex's own tree of
    /// downloaded packages), the LaTeX format in retex's cache, and the
    /// font data of LaTeX's default fonts. A later build with the same
    /// TeX Live year, bundle and identity, in this process or another
    /// (a [`crate::Worker`]), starts from them. A program calls it on a
    /// thread of its own when it starts, so that the user's first build
    /// takes the time of an ordinary build; when everything is ready, it
    /// takes a fraction of a second.
    ///
    /// With [`Identity::Auto`] (the default), whose builds run a document
    /// written for pdflatex as pdflatex, it makes both formats,
    /// lualatex's first (about 5 seconds to build), then pdflatex's
    /// (about 30); with [`Identity::LuaLatex`] or [`Identity::PdfLatex`],
    /// the one of that identity. Of the configuration,
    /// [`Retex::texlive`], [`Retex::bundle`], [`Retex::downloads`],
    /// [`Retex::on_progress`], [`Retex::cancel_token`] and
    /// [`Retex::timeout`] apply.
    ///
    /// ```no_run
    /// let tex = retex::Retex::new();
    /// let ready = std::thread::spawn({
    ///     let tex = tex.clone();
    ///     move || tex.prepare()
    /// });
    /// // ... later, the user's first document:
    /// ready.join().unwrap()?;
    /// let doc = tex.compile_file("paper.tex")?;
    /// # Ok::<(), retex::Error>(())
    /// ```
    ///
    /// # Errors
    ///
    /// As [`Retex::compile`]: [`Error::Failed`] when the format cannot be
    /// built (no TeX tree, or a package missing with downloads off).
    pub fn prepare(&self) -> Result<(), Error> {
        match self.options.identity {
            Identity::Auto => {
                self.prepare_lualatex()?;
                self.prepare_identity(Identity::PdfLatex)
            }
            identity => self.prepare_identity(identity),
        }
    }

    /// [`Retex::prepare`] for lualatex's format only, as Auto builds use it
    /// (for `retex prepare`).
    pub(crate) fn prepare_lualatex(&self) -> Result<(), Error> {
        self.prepare_identity(Identity::Auto)
    }

    /// [`Retex::prepare`] for one identity: a short document built with
    /// the configuration's tree and downloads.
    fn prepare_identity(&self, identity: Identity) -> Result<(), Error> {
        let tex = Retex {
            options: BuildOptions {
                passes: Some(1),
                identity,
                ..BuildOptions::default()
            },
            progress: self.progress.clone(),
            cancel: self.cancel.clone(),
            timeout: self.timeout,
            texlive: self.texlive,
            downloads: self.downloads,
            bundle: self.bundle.clone(),
            ..Retex::default()
        };
        tex.compile(r"\documentclass{article}\begin{document}x\end{document}")
            .map(|_| ())
    }

    /// [`compile_file`](Self::compile_file), with what the build wrote
    /// besides the PDF, also when it failed.
    pub fn compile_file_outcome(&self, path: impl AsRef<Path>) -> Outcome {
        let fail = |e: Error| Outcome {
            result: Err(e),
            outputs: Arc::default(),
            cancelled: false,
            timed_out: false,
        };
        let path = match std::path::absolute(path.as_ref()) {
            Ok(p) => p,
            Err(e) => return fail(Error::Io(e.to_string())),
        };
        if !path.is_file() {
            return fail(Error::Io(format!("{}: no such file", path.display())));
        }
        self.build(&Source::File(path), false)
    }

    /// Runs a build of `source` (with retex-odf's structure marks if
    /// `marked`).
    fn build(&self, source: &Source, marked: bool) -> Outcome {
        let _one = BUILD.lock().unwrap_or_else(|e| e.into_inner());
        let dir = match &self.keep_files {
            Some(d) => std::fs::create_dir_all(d)
                .and_then(|()| std::path::absolute(d))
                .map_err(|e| io(d, &e)),
            None => temp_dir(),
        };
        let dir = match dir {
            Ok(d) => d,
            Err(e) => {
                return Outcome {
                    result: Err(e),
                    outputs: Arc::default(),
                    cancelled: false,
                    timed_out: false,
                };
            }
        };
        let mut outputs = Outputs::default();
        let mut cancelled = false;
        let limit = Limit::start(self.cancel.as_ref(), self.timeout);
        let mut result = self.build_in(&dir, source, marked, &mut outputs, &mut cancelled, &limit);
        let timed_out = limit.finish();
        if timed_out {
            cancelled = true;
            let d = Diagnostic::error(&timeout_message(self.timeout));
            match &mut result {
                Ok(doc) => doc.diagnostics.push(d),
                Err(Error::Failed { diagnostics, .. }) => diagnostics.push(d),
                Err(_) => {}
            }
        }
        if self.keep_files.is_none() {
            let _ = std::fs::remove_dir_all(&dir);
        }
        let outputs = Arc::new(outputs);
        Outcome {
            result: result.map(|mut d| {
                d.outputs = outputs.clone();
                d
            }),
            outputs,
            cancelled,
            timed_out,
        }
    }

    fn build_in(
        &self,
        dir: &Path,
        source: &Source,
        marked: bool,
        outputs: &mut Outputs,
        cancelled: &mut bool,
        limit: &Limit,
    ) -> Result<Document, Error> {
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
        // Relative to the working directory when the file is in it, as
        // from the command line: SyncTeX and the messages name it so.
        let main_name = main
            .strip_prefix(&cwd)
            .unwrap_or(&main)
            .to_string_lossy()
            .replace('\\', "/");
        // The build directory relative to the working directory when it is
        // that directory (a document given as text): files found there
        // keep relative names, as SyncTeX's `Input:` lines show them.
        let out_dir = if cwd == dir {
            ".".to_owned()
        } else {
            dir.display().to_string()
        };
        let mut argv = vec![
            format!("--output-directory={out_dir}"),
            format!("--jobname={job}"),
            "--interaction=nonstopmode".to_owned(),
        ];
        let mut options = self.options.clone();
        if marked {
            options.synctex = false;
            options.symbols = false;
        }
        argv.extend(options.arguments());
        if self.accessible {
            argv.push("--accessible".to_owned());
        }
        if marked {
            argv.push("--output-format=odt".to_owned());
        }
        argv.push(main_name.clone());
        let mut args = cmdline::parse_args(argv.into_iter()).map_err(Error::Internal)?;
        args.embedded = true;
        args.cancel = limit.flag.clone();
        // Files older than this were not written by the build.
        let started = std::time::SystemTime::now() - std::time::Duration::from_millis(5);

        let saved = std::env::current_dir().ok();
        std::env::set_current_dir(&cwd).map_err(|e| io(&cwd, &e))?;
        let _back = CwdGuard(saved);
        crate::explain::set_main_file(&main_name);
        crate::explain::set_output_dir(Some(out_dir.as_str()).filter(|d| *d != "."));
        crate::report::configure(crate::report::Config {
            format: crate::report::Format::Json,
            quiet: true,
            ..Default::default()
        });
        crate::report::reset();
        crate::progress::reset_build();
        crate::texlive::prepare_embedded(self.texlive, self.downloads, self.bundle.clone())?;
        crate::json::start_capture();
        if let Some(ProgressFn(f)) = self.progress.clone().filter(|_| !marked) {
            let mut state = ProgressState::new(dir.to_path_buf());
            crate::json::set_sink(Box::new(move |line| {
                for p in state.progress(line) {
                    if let Ok(mut f) = f.lock() {
                        f(p);
                    }
                }
            }));
        }
        let run = move || {
            let mut driver = crate::driver::Driver::new(args, true, false, false);
            driver.run(false)
        };
        // WASI has no threads: the build runs on the calling thread, whose
        // stack the module makes large (`cargo xtask wasm`).
        let joined: Result<std::thread::Result<_>, Error> = if cfg!(target_os = "wasi") {
            Ok(Ok(run()))
        } else {
            std::thread::Builder::new()
                .name("retex".to_owned())
                .stack_size(crate::ENGINE_STACK)
                .spawn(run)
                .map_err(|e| Error::Internal(e.to_string()))
                .map(std::thread::JoinHandle::join)
        };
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
        let mut values = Vec::new();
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
                Some("symbols") => outputs.symbols = Some(v),
                Some("print_check") => outputs.print_checks.extend(PrintCheck::from_record(&v)),
                Some("pdfx") => outputs.pdfx_rules = PdfxRule::from_record(&v),
                Some("check") => values.push(v),
                _ => {}
            }
        }
        outputs.checks = Check::from_records(values.iter(), &outputs.print_checks, dir);
        if options.synctex {
            outputs.synctex = std::fs::read(dir.join(format!("{job}.synctex"))).ok();
        }
        let pdf_name = finished
            .as_ref()
            .and_then(|f| f["output"].as_str().map(str::to_owned));
        let skip = [
            pdf_name.unwrap_or_default(),
            format!("{job}.synctex"),
            format!("{job}.log"),
        ];
        outputs.written = written_since(dir, started, &skip, &self.files);
        let log_path = dir.join(format!("{job}.log"));
        let log = std::fs::read(&log_path)
            .map(|b| String::from_utf8_lossy(&b).into_owned())
            .unwrap_or_default();
        // A build cancelled before its pass (while it built the format)
        // ends without a pass: the token says why.
        if finished.as_ref().is_none_or(|f| f["passes"] == 0)
            && self.cancel.as_ref().is_some_and(CancelToken::is_cancelled)
        {
            *cancelled = true;
            diagnostics.push(Diagnostic::error(
                "the build was cancelled before its first pass (while it built the format)",
            ));
        }
        let finished = finished.unwrap_or_default();
        if let Some(also) = finished["also_output"].as_str() {
            outputs.pdfx = std::fs::read(dir.join(also)).ok();
        }
        *cancelled |= finished["status"] == "cancelled";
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
            outputs: Arc::default(),
            rebuild: (self.clone(), source.clone()),
            marked: OnceLock::new(),
        })
    }
}

/// The cancel flag of a build ([`Retex::cancel_token`]) with its time
/// limit ([`Retex::timeout`]): without a limit, the token's own flag;
/// with one, a flag of the build's that a thread sets when the token is
/// cancelled or the time is over.
pub(crate) struct Limit {
    flag: Option<Arc<std::sync::atomic::AtomicBool>>,
    watch: Option<(std::thread::JoinHandle<bool>, std::sync::mpsc::Sender<()>)>,
}

impl Limit {
    /// Starts the watch of `timeout` (and of `token`) for a build.
    pub(crate) fn start(
        token: Option<&CancelToken>,
        timeout: Option<std::time::Duration>,
    ) -> Limit {
        use std::sync::atomic::Ordering::Relaxed;
        let Some(timeout) = timeout else {
            return Limit {
                flag: token.map(|t| t.0.clone()),
                watch: None,
            };
        };
        let flag = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let (done, ended) = std::sync::mpsc::channel::<()>();
        let set = flag.clone();
        let token = token.cloned();
        let Some(deadline) = std::time::Instant::now().checked_add(timeout) else {
            // `Duration::MAX`: no limit.
            return Limit {
                flag: token.map(|t| t.0.clone()),
                watch: None,
            };
        };
        let watch = std::thread::Builder::new()
            .name("retex-timeout".to_owned())
            .spawn(move || {
                loop {
                    let now = std::time::Instant::now();
                    if now >= deadline {
                        set.store(true, Relaxed);
                        return true;
                    }
                    let wait = (deadline - now).min(std::time::Duration::from_millis(50));
                    match ended.recv_timeout(wait) {
                        Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                        _ => return false,
                    }
                    if token.as_ref().is_some_and(CancelToken::is_cancelled) {
                        set.store(true, Relaxed);
                    }
                }
            })
            .ok();
        Limit {
            flag: Some(flag),
            watch: watch.map(|w| (w, done)),
        }
    }

    /// The build ended: whether its time limit was over.
    pub(crate) fn finish(self) -> bool {
        let Some((watch, done)) = self.watch else {
            return false;
        };
        let _ = done.send(());
        watch.join().unwrap_or(false)
    }
}

/// The error of a build stopped by its time limit.
pub(crate) fn timeout_message(limit: Option<std::time::Duration>) -> String {
    format!(
        "the build was stopped after {} s, its time limit (Retex::timeout)",
        limit.map_or(0.0, |l| l.as_secs_f64())
    )
}

/// Draws page `page` (from 0) of the PDF file `pdf`, any PDF, as
/// [`Document::render_with`] draws a document's: a host's preview of a
/// project's PDF figures, for instance. Fonts the PDF does not embed and
/// what the SVG output leaves out are not drawn.
///
/// ```no_run
/// let figure = std::fs::read("figure.pdf")?;
/// let options = retex::RenderOptions::new().dpi(96.0);
/// let png = retex::render_pdf(&figure, 0, &options)?.to_png()?;
/// std::fs::write("figure.png", png)?;
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
///
/// # Errors
///
/// [`Error::NoSuchPage`] for a page the file does not have,
/// [`Error::InvalidArgument`] for a resolution that is not a positive
/// number or an image of more than 2^28 pixels, [`Error::Internal`] for a
/// file that cannot be read as a PDF.
pub fn render_pdf(pdf: &[u8], page: u32, options: &RenderOptions) -> Result<Image, Error> {
    check_dpi(options.dpi)?;
    let pdf = parse_pdf(pdf)?;
    let pages = pdf.page_count();
    if page >= pages {
        return Err(Error::NoSuchPage { page, pages });
    }
    let (svg, _warnings) = retex_svg::convert_page(&pdf, page + 1)
        .ok_or_else(|| Error::Internal(format!("page {page} cannot be read")))?;
    rasterize(&svg, options)
}

/// Removes the build files the command line keeps for document `main`
/// (`.retex/<job>-<hash>/` in its directory, the directory a build from
/// an editor runs in); `job` is the job name, by default the file's name.
/// The cache shared by all documents (fonts, formats, figures) is left
/// alone, as are the files of a library build ([`Retex::keep_files`]),
/// which are where the host put them, and those of a [`Worker`](crate::Worker)
/// (`.retex/worker-<job>/`). No build files is not an error.
///
/// ```no_run
/// retex::clean("thesis/thesis.tex", None)?;
/// # Ok::<(), std::io::Error>(())
/// ```
///
/// # Errors
///
/// The error of [`std::fs::canonicalize`] when `main` does not exist, or
/// of [`std::fs::remove_dir_all`].
pub fn clean(main: impl AsRef<Path>, job: Option<&str>) -> std::io::Result<()> {
    let main = main.as_ref();
    let abs = std::fs::canonicalize(main)?;
    let job = match job {
        Some(j) => j.to_owned(),
        None => abs
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default(),
    };
    let dir = abs
        .parent()
        .unwrap_or(Path::new("."))
        .join(".retex")
        .join(crate::jobfiles::aux_dir_name(&abs, &job));
    match std::fs::remove_dir_all(&dir) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        r => r,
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
    // WASI has no temporary directory of the system (std's `temp_dir`
    // panics there): `TMPDIR`, else a directory of retex's cache.
    let base = if cfg!(target_os = "wasi") {
        std::env::var_os("TMPDIR")
            .filter(|v| !v.is_empty())
            .map_or_else(|| crate::cache_dir().join("tmp"), PathBuf::from)
    } else {
        std::env::temp_dir()
    };
    let d = base.join(format!("retex-{}-{n}", retex_kpath::process_id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).map_err(|e| io(&d, &e))?;
    std::path::absolute(&d).map_err(|e| io(&d, &e))
}

/// A `diagnostic` record (see [`crate::json`]) as a [`Diagnostic`].
impl Diagnostic {
    /// An error with `message` only.
    pub(crate) fn error(message: &str) -> Diagnostic {
        Diagnostic {
            severity: Severity::Error,
            message: message.to_owned(),
            origin: None,
            file: None,
            line: None,
            column: None,
            source: None,
            notes: Vec::new(),
            help: Vec::new(),
            end_column: None,
            fixes: Vec::new(),
        }
    }
}

pub(crate) fn diagnostic(v: &serde_json::Value) -> Diagnostic {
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
        end_column: num("end_column"),
        fixes: v["fixes"]
            .as_array()
            .map(|a| {
                a.iter()
                    // A fix of another line (a `\usepackage` added to the
                    // preamble) is for editors, which take the LSP's.
                    .filter(|f| f.get("line").is_none())
                    .filter_map(|f| {
                        Some(Fix {
                            column: f["column"].as_u64()? as u32,
                            end_column: f["end_column"].as_u64()? as u32,
                            replacement: f["replacement"].as_str()?.to_owned(),
                            title: f["title"].as_str().map(str::to_owned),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default(),
    }
}

/// Turns the `progress` records of a build into [`Progress`] values. A
/// record of a new pass starts it (its `note` is why it runs); a new
/// `note` within a pass is a step between passes (`running biber`).
#[derive(Default)]
pub(crate) struct ProgressState {
    /// The pass of the last record.
    pass: u32,
    /// The note of the last record.
    note: Option<String>,
    /// The build's output directory, where its drafts are.
    out_dir: PathBuf,
}

impl ProgressState {
    /// The state of a build whose output directory is `out_dir`.
    pub(crate) fn new(out_dir: PathBuf) -> ProgressState {
        ProgressState {
            out_dir,
            ..ProgressState::default()
        }
    }

    pub(crate) fn progress(&mut self, line: &str) -> Vec<Progress> {
        let Ok(v) = serde_json::from_str::<serde_json::Value>(line) else {
            return Vec::new();
        };
        if v["type"].as_str() == Some("draft") {
            let pass = v["pass"].as_u64().unwrap_or(1) as u32;
            return v["output"]
                .as_str()
                .and_then(|name| std::fs::read(self.out_dir.join(name)).ok())
                .map(|pdf| Progress::Draft { pass, pdf })
                .into_iter()
                .collect();
        }
        if v["type"].as_str() != Some("progress") {
            return Vec::new();
        }
        let num = |k: &str| v[k].as_u64().map(|n| n as u32);
        let text = |k: &str| v[k].as_str().map(str::to_owned);
        let pass = num("pass").unwrap_or(1);
        let note = text("note");
        if pass != self.pass {
            self.pass = pass;
            self.note.clone_from(&note);
            return vec![Progress::Pass {
                n: pass,
                reason: note,
            }];
        }
        if note.is_some() && note != self.note {
            self.note.clone_from(&note);
            return note
                .map(|what| Progress::Step { what })
                .into_iter()
                .collect();
        }
        vec![match text("file") {
            Some(name) => Progress::File { name },
            None => Progress::Pages {
                shipped: num("pages").unwrap_or(0),
                expected: num("expected"),
            },
        }]
    }
}

/// The files under `dir` modified since `since`, by name relative to
/// `dir`, except those named in `skip` and the input files `inputs` the
/// build put there.
fn written_since(
    dir: &Path,
    since: std::time::SystemTime,
    skip: &[String],
    inputs: &[(String, Vec<u8>)],
) -> Files {
    let mut out = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&d) else {
            continue;
        };
        for e in entries.flatten() {
            let p = e.path();
            let Ok(meta) = e.metadata() else {
                continue;
            };
            if meta.is_dir() {
                stack.push(p);
                continue;
            }
            let Ok(rel) = p.strip_prefix(dir) else {
                continue;
            };
            let name = rel.to_string_lossy().replace('\\', "/");
            if skip.contains(&name) || inputs.iter().any(|(n, _)| *n == name) {
                continue;
            }
            if meta.modified().is_ok_and(|t| t >= since)
                && let Ok(data) = std::fs::read(&p)
            {
                out.push((name, data));
            }
        }
    }
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

impl Document {
    /// A document a worker built: `finished` is its `finished` record.
    pub(crate) fn from_worker(
        pdf: Vec<u8>,
        finished: &serde_json::Value,
        log: String,
        diagnostics: Vec<Diagnostic>,
        outputs: Arc<Outputs>,
        options: Retex,
        main: PathBuf,
    ) -> Document {
        Document {
            pdf,
            pages: finished["pages"].as_u64().unwrap_or(0) as u32,
            passes: finished["passes"].as_u64().unwrap_or(1) as u32,
            seconds: finished["seconds"].as_f64().unwrap_or(0.0),
            log,
            diagnostics,
            outputs,
            rebuild: (options, Source::File(main)),
            marked: OnceLock::new(),
        }
    }

    /// The PDF file.
    pub fn pdf(&self) -> &[u8] {
        &self.pdf
    }

    /// What the build wrote besides the PDF.
    pub fn outputs(&self) -> &Outputs {
        &self.outputs
    }

    /// The SyncTeX data, when asked for ([`Retex::synctex`]).
    pub fn synctex(&self) -> Option<&[u8]> {
        self.outputs.synctex()
    }

    /// The `symbols` record, when asked for ([`Retex::symbols`]).
    pub fn symbols(&self) -> Option<&serde_json::Value> {
        self.outputs.symbols()
    }

    /// The PDF/X, when asked for ([`Retex::pdfx`]).
    pub fn pdfx(&self) -> Option<&[u8]> {
        self.outputs.pdfx()
    }

    /// The print checks of the PDF/X (GWG 2022): what printers' preflight
    /// flags, with its place on the page and in the source.
    pub fn print_checks(&self) -> &[PrintCheck] {
        self.outputs.print_checks()
    }

    /// The rules of the PDF/X standard and their problems.
    pub fn pdfx_rules(&self) -> &[PdfxRule] {
        self.outputs.pdfx_rules()
    }

    /// Every check of the PDF/X and of a tagged PDF, with its result
    /// ([`Outputs::checks`]).
    pub fn checks(&self) -> &[Check] {
        self.outputs.checks()
    }

    /// The accessibility checks (of `--accessible`, or of a document
    /// with tagging): the diagnostics of origin `accessibility`.
    pub fn accessibility_checks(&self) -> impl Iterator<Item = &Diagnostic> {
        self.diagnostics
            .iter()
            .filter(|d| d.origin.as_deref() == Some("accessibility"))
    }

    /// The files the build wrote besides the PDF ([`Outputs::written`]).
    pub fn written(&self) -> &[(String, Vec<u8>)] {
        self.outputs.written()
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

    /// The document as one SVG document of all its pages, laid out as
    /// Inkscape lays out a multi-page document: side by side on one
    /// canvas whose size is the first page's, so that a browser shows the
    /// first page only. Text is kept as `<text>` elements where it can be
    /// (drawn with the viewer's fonts); [`Document::page_to_svg`] gives
    /// one page with its glyphs as outlines.
    pub fn to_svg(&self) -> Result<String, Error> {
        let pdf = parse_pdf(&self.pdf)?;
        Ok(retex_svg::convert(&pdf).svg)
    }

    /// Page `page` (numbered from 0) as an SVG document of its own: the
    /// page's size in points (`width="…pt"`, the `viewBox` in PDF
    /// points), no background, glyphs as outlines, so that it shows the
    /// same without the document's fonts. It is the picture
    /// [`Document::render_with`] draws, for a formula or a
    /// [`Typeset`](crate::Typeset) fragment placed in a web page or
    /// another program.
    ///
    /// # Errors
    ///
    /// [`Error::NoSuchPage`] for a page the document does not have,
    /// [`Error::Internal`] if the PDF cannot be read.
    pub fn page_to_svg(&self, page: u32) -> Result<String, Error> {
        self.page_to_svg_with(page, &SvgOptions::new())
    }

    /// Page `page` (numbered from 0) as [`Document::page_to_svg`] writes
    /// it, its ids as `options` has them (see [`SvgOptions`]).
    ///
    /// # Errors
    ///
    /// As [`Document::page_to_svg`].
    pub fn page_to_svg_with(&self, page: u32, options: &SvgOptions) -> Result<String, Error> {
        let pdf = parse_pdf(&self.pdf)?;
        let pages = pdf.page_count();
        if page >= pages {
            return Err(Error::NoSuchPage { page, pages });
        }
        let prefix = options.page_prefix(page + 1);
        let (svg, _warnings) = retex_svg::convert_page_with_ids(&pdf, page + 1, &prefix)
            .ok_or_else(|| Error::Internal(format!("page {page} cannot be read")))?;
        Ok(svg.svg)
    }

    /// Every page as an SVG document of its own, as
    /// [`Document::page_to_svg`] makes them, with the PDF read once: for
    /// the pages of a batch of fragments. The pages' ids differ, so they
    /// can be placed inline in one HTML page.
    ///
    /// # Errors
    ///
    /// [`Error::Internal`] if the PDF cannot be read.
    pub fn pages_to_svg(&self) -> Result<Vec<String>, Error> {
        self.pages_to_svg_with(&SvgOptions::new())
    }

    /// Every page as [`Document::pages_to_svg`] writes them, their ids as
    /// `options` has them (see [`SvgOptions`]).
    ///
    /// # Errors
    ///
    /// As [`Document::pages_to_svg`].
    pub fn pages_to_svg_with(&self, options: &SvgOptions) -> Result<Vec<String>, Error> {
        let pdf = parse_pdf(&self.pdf)?;
        struct NoHooks;
        impl retex_svg::Hooks for NoHooks {}
        let (pages, _warnings) =
            retex_svg::convert_pages_with_ids(&pdf, &mut NoHooks, &|i| options.page_prefix(i));
        Ok(pages.into_iter().map(|p| p.svg).collect())
    }

    /// Page `page` (numbered from 0) as an image of `dpi` dots per inch,
    /// on white (see [`Document::render_with`]).
    pub fn render(&self, page: u32, dpi: f64) -> Result<Image, Error> {
        self.render_with(page, &RenderOptions::new().dpi(dpi))
    }

    /// Page `page` (numbered from 0) as an image, drawn as `options` say.
    ///
    /// ```no_run
    /// # let doc = retex::Retex::new().compile("")?;
    /// let options = retex::RenderOptions::new().dpi(300.0).transparent(true).crop(true);
    /// let png = doc.render_with(0, &options)?.to_png()?;
    /// # let _ = png;
    /// # Ok::<(), retex::Error>(())
    /// ```
    ///
    /// # Errors
    ///
    /// [`Error::NoSuchPage`] for a page the document does not have,
    /// [`Error::InvalidArgument`] for a resolution that is not a positive
    /// number or an image of more than 2^28 pixels.
    /// The page goes through its SVG document (the one of
    /// [`Document::page_to_svg`], glyphs as outlines), drawn by resvg;
    /// what the SVG output leaves out is not drawn.
    pub fn render_with(&self, page: u32, options: &RenderOptions) -> Result<Image, Error> {
        render_pdf(&self.pdf, page, options)
    }

    /// Every page as an image, drawn as `options` say (several pages at a
    /// time, on as many threads as there are processors).
    pub fn render_all(&self, options: &RenderOptions) -> Result<Vec<Image>, Error> {
        check_dpi(options.dpi)?;
        let pdf = parse_pdf(&self.pdf)?;
        struct NoHooks;
        impl retex_svg::Hooks for NoHooks {}
        let (pages, _warnings) = retex_svg::convert_pages(&pdf, &mut NoHooks);
        let threads = std::thread::available_parallelism()
            .map_or(1, usize::from)
            .min(pages.len())
            .max(1);
        let chunk = pages.len().div_ceil(threads).max(1);
        std::thread::scope(|s| {
            let handles: Vec<_> = pages
                .chunks(chunk)
                .map(|c| s.spawn(move || c.iter().map(|p| rasterize(p, options)).collect()))
                .collect();
            let mut out = Vec::with_capacity(pages.len());
            for h in handles {
                let images: Result<Vec<Image>, Error> = h
                    .join()
                    .map_err(|_| Error::Internal("rendering a page panicked".to_owned()))?;
                out.extend(images?);
            }
            Ok(out)
        })
    }

    /// Page `page` (numbered from 0) as a PNG file of `dpi` dots per inch,
    /// on white (for other options, [`Document::render_with`] and
    /// [`Image::to_png`]).
    pub fn to_png(&self, page: u32, dpi: f64) -> Result<Vec<u8>, Error> {
        self.render(page, dpi)?.to_png()
    }

    /// The document as an OpenDocument text document (`.odt`), its text
    /// flowing. The first conversion to ODT, ODP, HTML, EPUB, Markdown,
    /// DOCX or PPTX builds the document again, with the marks of its structure,
    /// in this process and with the options and source of the first
    /// build (for a [`Worker`](crate::Worker)'s document, from the
    /// project's files on disk, without its overlay and sandbox).
    ///
    /// # Errors
    ///
    /// The errors of [`Retex::compile`], from that second build.
    pub fn to_odt(&self) -> Result<Vec<u8>, Error> {
        Ok(self.convert(OutputFormat::Odt, "")?.0)
    }

    /// The document as an Office Open XML text document (`.docx`, as Word
    /// reads it), its text flowing (experimental). Fonts are named, not
    /// embedded; formulas are pictures.
    pub fn to_docx(&self) -> Result<Vec<u8>, Error> {
        Ok(self.convert(OutputFormat::Docx, "")?.0)
    }

    /// The document as an OpenDocument presentation (`.odp`), a slide per
    /// page.
    pub fn to_odp(&self) -> Result<Vec<u8>, Error> {
        Ok(self.convert(OutputFormat::Odp, "")?.0)
    }

    /// The document as an Office Open XML presentation (`.pptx`, as
    /// PowerPoint reads it), a slide per beamer frame, its overlays as
    /// animations (experimental). Fonts are named, not embedded.
    pub fn to_pptx(&self) -> Result<Vec<u8>, Error> {
        Ok(self.convert(OutputFormat::Pptx, "")?.0)
    }

    /// The document as one HTML file (fonts, pictures and images in it).
    pub fn to_html(&self) -> Result<String, Error> {
        self.to_html_with(&WebOptions::new())
    }

    /// The same as `options` say.
    pub fn to_html_with(&self, options: &WebOptions) -> Result<String, Error> {
        let data = self.convert_web(OutputFormat::Html, "", options)?.0;
        Ok(String::from_utf8_lossy(&data).into_owned())
    }

    /// The document as an EPUB publication (`.epub`), its text flowing, a
    /// file per chapter or section and formulas in MathML (experimental).
    pub fn to_epub(&self) -> Result<Vec<u8>, Error> {
        self.to_epub_with(&WebOptions::new())
    }

    /// The same as `options` say.
    pub fn to_epub_with(&self, options: &WebOptions) -> Result<Vec<u8>, Error> {
        Ok(self.convert_web(OutputFormat::Epub, "", options)?.0)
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
        self.convert_web(format, media, &WebOptions::new())
    }

    /// The same, HTML and EPUB as `web` says.
    fn convert_web(
        &self,
        format: OutputFormat,
        media: &str,
        web: &WebOptions,
    ) -> Result<(Vec<u8>, Files), Error> {
        let marked = self
            .marked
            .get_or_init(|| {
                let (retex, source) = &self.rebuild;
                retex.build(source, true).result.map(|d| d.pdf)
            })
            .clone()?;
        let pdf = parse_pdf(&marked)?;
        let doc_dir = match &self.rebuild {
            (r, _) if r.working_dir.is_some() => r.working_dir.clone().unwrap_or_default(),
            (_, Source::File(p)) => p.parent().map(Path::to_path_buf).unwrap_or_default(),
            _ => PathBuf::new(),
        };
        let (html, epub) = web.writers();
        let web = (&html, &epub);
        let (data, files, _warnings) =
            crate::convert::convert_odf(&pdf, format, &doc_dir, media, web, "document", false);
        Ok((data, files))
    }
}

fn parse_pdf(data: &[u8]) -> Result<retex_pdf_reader::PdfFile, Error> {
    retex_pdf_reader::PdfFile::parse(data).map_err(|e| Error::Internal(format!("PDF: {e}")))
}

/// The largest image [`Document::render`] makes, in pixels (1 GiB of
/// RGBA; an A4 page at 1200 dpi is 139 million pixels).
const MAX_PIXELS: f64 = (1u64 << 28) as f64;

fn check_dpi(dpi: f64) -> Result<(), Error> {
    if dpi.is_finite() && dpi > 0.0 {
        Ok(())
    } else {
        Err(Error::InvalidArgument(format!(
            "the resolution must be a positive number of dots per inch, not {dpi}"
        )))
    }
}

/// Draws the SVG document of a page.
fn rasterize(page: &retex_svg::Page, options: &RenderOptions) -> Result<Image, Error> {
    use resvg::{tiny_skia, usvg};
    let scale = options.dpi / 72.0;
    // Rounded up, as pdftoppm does (not up for a rounding error).
    let width = (page.width * scale - 1e-6).ceil().max(1.0);
    let height = (page.height * scale - 1e-6).ceil().max(1.0);
    if width * height > MAX_PIXELS {
        return Err(Error::InvalidArgument(format!(
            "a page of {width} × {height} pixels is too large (at most {MAX_PIXELS} pixels): \
             lower the resolution"
        )));
    }
    let tree = usvg::Tree::from_str(&page.svg, &usvg::Options::default())
        .map_err(|e| Error::Internal(format!("the page's SVG: {e}")))?;
    let (w, h) = (width as u32, height as u32);
    let mut pixmap = tiny_skia::Pixmap::new(w, h)
        .ok_or_else(|| Error::InvalidArgument(format!("no image of {w} × {h} pixels")))?;
    if !options.transparent {
        pixmap.fill(tiny_skia::Color::WHITE);
    }
    let size = tree.size();
    // The resolution exactly, the last column and row partly covered.
    let transform = tiny_skia::Transform::from_scale(
        (page.width * scale) as f32 / size.width(),
        (page.height * scale) as f32 / size.height(),
    );
    // tiny-skia panics on some extreme geometry (from a damaged included
    // PDF file).
    retex_image::contained(|| resvg::render(&tree, transform, &mut pixmap.as_mut()))
        .ok_or_else(|| Error::Internal("the page could not be drawn".to_owned()))?;
    let (x0, y0, x1, y1) = if options.crop {
        let margin = (2.0 * scale).round().max(1.0) as u32;
        match ink_box(&pixmap) {
            Some((x0, y0, x1, y1)) => (
                x0.saturating_sub(margin),
                y0.saturating_sub(margin),
                (x1 + margin).min(w),
                (y1 + margin).min(h),
            ),
            None => (0, 0, 1, 1),
        }
    } else {
        (0, 0, w, h)
    };
    // Straight alpha, from tiny-skia's premultiplied pixels.
    let pixels = pixmap.pixels();
    let mut rgba = Vec::with_capacity(((x1 - x0) * (y1 - y0) * 4) as usize);
    for y in y0..y1 {
        let row = &pixels[(y * w) as usize..((y + 1) * w) as usize];
        for p in &row[x0 as usize..x1 as usize] {
            let c = p.demultiply();
            rgba.extend_from_slice(&[c.red(), c.green(), c.blue(), c.alpha()]);
        }
    }
    Ok(Image {
        width: x1 - x0,
        height: y1 - y0,
        rgba,
    })
}

/// The box (`x0`, `y0` included, `x1`, `y1` excluded) of the pixels of
/// `pixmap` that are not white once on white, `None` if there are none.
fn ink_box(pixmap: &resvg::tiny_skia::Pixmap) -> Option<(u32, u32, u32, u32)> {
    let w = pixmap.width();
    let mut b: Option<(u32, u32, u32, u32)> = None;
    for (y, row) in pixmap.pixels().chunks_exact(w as usize).enumerate() {
        // On white, a premultiplied channel c of alpha a gives c + 255 − a:
        // white unless c < a.
        let ink = |p: &&resvg::tiny_skia::PremultipliedColorU8| {
            let a = p.alpha();
            p.red() < a || p.green() < a || p.blue() < a
        };
        let Some(first) = row.iter().position(|p| ink(&p)) else {
            continue;
        };
        let last = row.iter().rposition(|p| ink(&p)).unwrap_or(first);
        let y = y as u32;
        let (first, last) = (first as u32, last as u32 + 1);
        b = Some(match b {
            None => (first, y, last, y + 1),
            Some((x0, y0, x1, _)) => (x0.min(first), y0, x1.max(last), y + 1),
        });
    }
    b
}
