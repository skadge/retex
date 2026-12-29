//! Python bindings for retex (the `retex._retex` extension module; the
//! `retex` package in `python/retex` wraps it).
//!
//! ```python
//! import retex
//! doc = retex.Retex()(r"\documentclass{article}\begin{document}Hi\end{document}")
//! open("hi.pdf", "wb").write(doc.to_pdf())
//! ```
//!
//! Builds release the GIL: other Python threads run meanwhile (retex
//! runs one build at a time, see the `retex` crate's `embed` module).

use std::path::PathBuf;
use std::sync::Arc;

use pyo3::IntoPyObjectExt;
use pyo3::create_exception;
use pyo3::exceptions::{PyException, PyImportError, PyIndexError, PyOSError, PyValueError};
use pyo3::prelude::*;
use pyo3::types::{PyByteArray, PyBytes, PyDict, PyList};

create_exception!(
    retex,
    RetexError,
    PyException,
    "A build that wrote no output; `diagnostics` and `log` say why."
);

/// A retex configuration; calling it compiles a document.
#[pyclass(module = "retex", name = "Retex", frozen)]
struct PyRetex {
    inner: retex::Retex,
    /// Its `repr`: the options given (the names of the files only).
    repr: String,
}

/// A compiled document.
#[pyclass(module = "retex", name = "Document", frozen)]
struct PyDocument {
    inner: Arc<retex::Document>,
}

/// A diagnostic of a build.
#[pyclass(module = "retex", name = "Diagnostic", frozen, get_all)]
#[derive(Clone)]
struct PyDiagnostic {
    /// `"error"`, `"warning"`, `"note"` or `"hint"`.
    severity: &'static str,
    /// The message.
    message: String,
    /// Who reports it (`"LaTeX"`, `"Package hyperref"`), `None` for TeX.
    origin: Option<String>,
    /// The file, relative to the document's directory when it is in it.
    file: Option<String>,
    /// The line, from 1.
    line: Option<u32>,
    /// The column, from 1.
    column: Option<u32>,
    /// The source line.
    source: Option<String>,
    /// More about it.
    notes: Vec<String>,
    /// How to fix it.
    help: Vec<String>,
    /// What it is about: `"layout"` for lines and pages too full or
    /// stretched too far, `None` where retex does not say.
    category: Option<&'static str>,
}

impl From<&retex::Diagnostic> for PyDiagnostic {
    fn from(d: &retex::Diagnostic) -> PyDiagnostic {
        PyDiagnostic {
            severity: match d.severity {
                retex::Severity::Error => "error",
                retex::Severity::Warning => "warning",
                retex::Severity::Note => "note",
                retex::Severity::Hint => "hint",
            },
            message: d.message.clone(),
            origin: d.origin.clone(),
            file: d.file.clone(),
            line: d.line,
            column: d.column,
            source: d.source.clone(),
            notes: d.notes.clone(),
            help: d.help.clone(),
            category: d.category.map(retex::Category::id),
        }
    }
}

#[pymethods]
impl PyDiagnostic {
    fn __str__(&self) -> String {
        let mut s = String::new();
        if let Some(f) = &self.file {
            s.push_str(f);
            s.push(':');
            if let Some(l) = self.line {
                s.push_str(&format!("{l}:"));
            }
            s.push(' ');
        }
        s.push_str(&format!("{}: {}", self.severity, self.message));
        s
    }

    fn __repr__(&self, py: Python<'_>) -> PyResult<String> {
        Ok(format!(
            "Diagnostic(severity={}, message={}, file={}, line={})",
            repr(py, self.severity)?,
            repr(py, self.message.as_str())?,
            repr(py, self.file.as_deref())?,
            repr(py, self.line)?
        ))
    }
}

/// Python's `repr` of `value`.
fn repr<'py, T: IntoPyObject<'py>>(py: Python<'py>, value: T) -> PyResult<String> {
    Ok(value.into_bound_py_any(py)?.repr()?.to_string())
}

/// A retex error as a Python exception.
fn error(py: Python<'_>, e: retex::Error) -> PyErr {
    match e {
        retex::Error::Failed { diagnostics, log } => {
            let err = RetexError::new_err(
                retex::Error::Failed {
                    diagnostics: diagnostics.clone(),
                    log: log.clone(),
                }
                .to_string(),
            );
            let value = err.value(py);
            let list: Vec<PyDiagnostic> = diagnostics.iter().map(PyDiagnostic::from).collect();
            let _ = value.setattr("diagnostics", list);
            let _ = value.setattr("log", log);
            err
        }
        retex::Error::Io(m) => PyOSError::new_err(m),
        e @ retex::Error::NoSuchPage { .. } => PyIndexError::new_err(e.to_string()),
        retex::Error::InvalidArgument(m) => PyValueError::new_err(m),
        retex::Error::Internal(m) => RetexError::new_err(format!("internal error in retex: {m}")),
    }
}

#[pymethods]
impl PyRetex {
    /// `Retex(passes=None, shell_escape=None, accessible=False,
    /// working_dir=None, job_name=None, files=None, keep_files=None,
    /// texlive=None, downloads=None, bundle=None, shell=None,
    /// texinputs=None)`.
    ///
    /// `shell` is what the shell escape may run: `"in-process"` (the
    /// default: only the commands retex answers itself, such as minted's
    /// `latexminted`, and no program), `"off"`, `"restricted"` (TeX Live's
    /// list, as `retex doc.tex`) or `"on"`; `shell_escape=True` is
    /// `"on"`, `shell_escape=False` `"off"`.
    ///
    /// `files` maps names to contents (`str` or `bytes`): files the
    /// document reads, put in the build's directory. `texlive` is a TeX
    /// Live year, `downloads` one of `"settings"`, `"always"` and
    /// `"never"`, and `bundle` the path of a bundle of TeX Live packages
    /// (by default the one of the package `retex-data`, when it is
    /// installed: `pip install retex[bundled]`). `texinputs` is TeX's
    /// search path for the builds, as `TEXINPUTS` gives it (`"./style//:"`
    /// searches `style/` and its subfolders, then the default path).
    #[new]
    #[pyo3(signature = (*, passes=None, shell_escape=None, accessible=false,
        working_dir=None, job_name=None, files=None, keep_files=None,
        texlive=None, downloads=None, bundle=None, shell=None, texinputs=None))]
    #[allow(clippy::too_many_arguments)]
    fn new(
        py: Python<'_>,
        passes: Option<u32>,
        shell_escape: Option<bool>,
        accessible: bool,
        working_dir: Option<PathBuf>,
        job_name: Option<String>,
        files: Option<&Bound<'_, PyDict>>,
        keep_files: Option<PathBuf>,
        texlive: Option<u16>,
        downloads: Option<String>,
        bundle: Option<PathBuf>,
        shell: Option<String>,
        texinputs: Option<String>,
    ) -> PyResult<PyRetex> {
        let mut r = retex::Retex::new().accessible(accessible);
        let mut options = Vec::new();
        if let Some(on) = shell_escape {
            r = r.shell_escape(on);
        }
        if let Some(m) = &shell {
            r = r.shell(match m.as_str() {
                "off" => retex::ShellEscape::Off,
                "in-process" => retex::ShellEscape::InProcess,
                "restricted" => retex::ShellEscape::Restricted,
                "on" => retex::ShellEscape::On,
                _ => {
                    return Err(PyValueError::new_err(
                        "shell must be \"off\", \"in-process\", \"restricted\" or \"on\"",
                    ));
                }
            });
        }
        if let Some(y) = texlive {
            options.push(format!("texlive={y}"));
            r = r.texlive(y);
        }
        if let Some(d) = downloads {
            r = r.downloads(match d.as_str() {
                "settings" => retex::Downloads::Settings,
                "always" => retex::Downloads::Always,
                "never" => retex::Downloads::Never,
                _ => {
                    return Err(PyValueError::new_err(
                        "downloads must be \"settings\", \"always\" or \"never\"",
                    ));
                }
            });
            options.push(format!("downloads={}", repr(py, d.as_str())?));
        }
        // The bundle of the package retex-data, when it is installed.
        let bundle = match bundle {
            Some(b) => {
                options.push(format!("bundle={}", repr(py, b.to_string_lossy())?));
                Some(b)
            }
            None => py
                .import("retex_data")
                .and_then(|m| m.call_method0("archive"))
                .and_then(|p| p.extract::<PathBuf>())
                .ok(),
        };
        if let Some(b) = bundle {
            r = r.bundle(b);
        }
        if let Some(n) = passes {
            if n == 0 {
                return Err(PyValueError::new_err("passes must be at least 1"));
            }
            r = r.passes(n);
            options.push(format!("passes={n}"));
        }
        if let Some(on) = shell_escape {
            options.push(format!(
                "shell_escape={}",
                if on { "True" } else { "False" }
            ));
        }
        if accessible {
            options.push("accessible=True".to_owned());
        }
        if let Some(d) = working_dir {
            options.push(format!("working_dir={}", repr(py, d.to_string_lossy())?));
            r = r.working_dir(d);
        }
        if let Some(j) = job_name {
            options.push(format!("job_name={}", repr(py, j.as_str())?));
            r = r.job_name(j);
        }
        if let Some(files) = files {
            let mut names = Vec::new();
            for (k, v) in files.iter() {
                let name: String = k.extract()?;
                let data: Vec<u8> = if let Ok(s) = v.extract::<String>() {
                    s.into_bytes()
                } else {
                    v.extract::<Vec<u8>>()?
                };
                names.push(repr(py, name.as_str())?);
                r = r.file(name, data);
            }
            options.push(format!("files=[{}]", names.join(", ")));
        }
        if let Some(d) = keep_files {
            options.push(format!("keep_files={}", repr(py, d.to_string_lossy())?));
            r = r.keep_files(d);
        }
        if let Some(m) = &shell {
            options.push(format!("shell={}", repr(py, m.as_str())?));
        }
        if let Some(p) = texinputs {
            options.push(format!("texinputs={}", repr(py, p.as_str())?));
            r = r.texinputs(p);
        }
        Ok(PyRetex {
            inner: r,
            repr: format!("Retex({})", options.join(", ")),
        })
    }

    /// Compiles the document `source` (the text of a `.tex` file).
    fn compile(&self, py: Python<'_>, source: &str) -> PyResult<PyDocument> {
        let r = self.inner.clone();
        let source = source.to_owned();
        let doc = py
            .detach(move || r.compile(&source))
            .map_err(|e| error(py, e))?;
        Ok(PyDocument {
            inner: Arc::new(doc),
        })
    }

    /// Compiles the document file `path`.
    fn compile_file(&self, py: Python<'_>, path: PathBuf) -> PyResult<PyDocument> {
        let r = self.inner.clone();
        let doc = py
            .detach(move || r.compile_file(&path))
            .map_err(|e| error(py, e))?;
        Ok(PyDocument {
            inner: Arc::new(doc),
        })
    }

    /// Makes what a first build makes before it typesets (the TeX tree,
    /// lualatex's and pdflatex's formats, the default fonts' data), so that the first
    /// document builds as fast as later ones. Releases the GIL: call it
    /// on a thread of its own when the program starts.
    fn prepare(&self, py: Python<'_>) -> PyResult<()> {
        let r = self.inner.clone();
        py.detach(move || r.prepare()).map_err(|e| error(py, e))
    }

    /// `tex(source)`: compiles the document `source`.
    fn __call__(&self, py: Python<'_>, source: &str) -> PyResult<PyDocument> {
        self.compile(py, source)
    }

    fn __repr__(&self) -> String {
        self.repr.clone()
    }
}

#[pymethods]
impl PyDocument {
    /// The PDF file.
    fn to_pdf<'py>(&self, py: Python<'py>) -> Bound<'py, PyBytes> {
        PyBytes::new(py, self.inner.pdf())
    }

    /// One SVG document of all the pages.
    fn to_svg(&self, py: Python<'_>) -> PyResult<String> {
        let d = Arc::clone(&self.inner);
        py.detach(move || d.to_svg()).map_err(|e| error(py, e))
    }

    /// An OpenDocument text document (`.odt`). The first conversion to
    /// ODT, ODP, HTML, EPUB, Markdown, DOCX or PPTX builds the document
    /// again.
    fn to_odt<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyBytes>> {
        let d = Arc::clone(&self.inner);
        let data = py.detach(move || d.to_odt()).map_err(|e| error(py, e))?;
        Ok(PyBytes::new(py, &data))
    }

    /// An Office Open XML text document (`.docx`, as Word reads it;
    /// experimental): the fonts named, not embedded.
    fn to_docx<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyBytes>> {
        let d = Arc::clone(&self.inner);
        let data = py.detach(move || d.to_docx()).map_err(|e| error(py, e))?;
        Ok(PyBytes::new(py, &data))
    }

    /// An Office Open XML presentation (`.pptx`, as PowerPoint reads it;
    /// experimental): a slide per beamer frame, the fonts named, not
    /// embedded.
    fn to_pptx<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyBytes>> {
        let d = Arc::clone(&self.inner);
        let data = py.detach(move || d.to_pptx()).map_err(|e| error(py, e))?;
        Ok(PyBytes::new(py, &data))
    }

    /// An OpenDocument presentation (`.odp`), a slide per page.
    fn to_odp<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyBytes>> {
        let d = Arc::clone(&self.inner);
        let data = py.detach(move || d.to_odp()).map_err(|e| error(py, e))?;
        Ok(PyBytes::new(py, &data))
    }

    /// One HTML file (fonts, pictures and images in it). `layout`:
    /// "accurate" (the default), the document's fonts, sizes and spaces, or
    /// "simple", the structure with a short style sheet; `css`: the text of
    /// a style sheet to add after it; `page_references`: "keep" (the
    /// default in this layout), the numbers of `\pageref`, or "replace",
    /// links without them.
    #[pyo3(signature = (*, layout=None, css=None, page_references=None))]
    fn to_html(
        &self,
        py: Python<'_>,
        layout: Option<&str>,
        css: Option<String>,
        page_references: Option<&str>,
    ) -> PyResult<String> {
        let d = Arc::clone(&self.inner);
        let options = web_options(layout, css, page_references)?;
        py.detach(move || d.to_html_with(&options))
            .map_err(|e| error(py, e))
    }

    /// An EPUB publication (experimental): a file per chapter or section,
    /// the formulas in MathML. The arguments are those of `to_html`,
    /// but "simple" and "replace" are the defaults.
    #[pyo3(signature = (*, layout=None, css=None, page_references=None))]
    fn to_epub<'py>(
        &self,
        py: Python<'py>,
        layout: Option<&str>,
        css: Option<String>,
        page_references: Option<&str>,
    ) -> PyResult<Bound<'py, PyBytes>> {
        let d = Arc::clone(&self.inner);
        let options = web_options(layout, css, page_references)?;
        let data = py
            .detach(move || d.to_epub_with(&options))
            .map_err(|e| error(py, e))?;
        Ok(PyBytes::new(py, &data))
    }

    /// `(text, files)`: Markdown, its pictures referred to as
    /// `<media>/<name>`, and the pictures, a dict of names to bytes.
    #[pyo3(signature = (media="media"))]
    fn markdown<'py>(
        &self,
        py: Python<'py>,
        media: &str,
    ) -> PyResult<(String, Bound<'py, PyDict>)> {
        let d = Arc::clone(&self.inner);
        let media = media.to_owned();
        let m = py
            .detach(move || d.to_markdown(&media))
            .map_err(|e| error(py, e))?;
        let files = PyDict::new(py);
        for (name, data) in &m.files {
            files.set_item(name, PyBytes::new(py, data))?;
        }
        Ok((m.text, files))
    }

    /// The Markdown text, its pictures referred to as `<media>/<name>`
    /// (see `markdown` for the pictures themselves).
    #[pyo3(signature = (media="media"))]
    fn to_markdown(&self, py: Python<'_>, media: &str) -> PyResult<String> {
        Ok(self.markdown(py, media)?.0)
    }

    /// Writes the document to `path`, in the format its extension names:
    /// `.pdf`, `.svg`, `.odt`, `.odp`, `.html`, `.epub`, `.md` (with the
    /// pictures in `<stem>_files/` beside it), `.docx` or `.pptx`.
    fn save(&self, py: Python<'_>, path: PathBuf) -> PyResult<()> {
        let ext = path
            .extension()
            .map(|e| e.to_string_lossy().to_ascii_lowercase())
            .unwrap_or_default();
        let write = |p: &std::path::Path, data: &[u8]| -> PyResult<()> {
            std::fs::write(p, data).map_err(|e| PyOSError::new_err(format!("{}: {e}", p.display())))
        };
        match ext.as_str() {
            "pdf" => write(&path, self.inner.pdf()),
            "svg" => write(&path, self.to_svg(py)?.as_bytes()),
            "odt" => write(&path, self.to_odt(py)?.as_bytes()),
            "odp" => write(&path, self.to_odp(py)?.as_bytes()),
            "docx" => write(&path, self.to_docx(py)?.as_bytes()),
            "pptx" => write(&path, self.to_pptx(py)?.as_bytes()),
            "epub" => write(&path, self.to_epub(py, None, None, None)?.as_bytes()),
            "html" | "htm" => write(&path, self.to_html(py, None, None, None)?.as_bytes()),
            "md" => {
                let stem = path
                    .file_stem()
                    .map(|s| s.to_string_lossy().into_owned())
                    .unwrap_or_default();
                let media = format!("{stem}_files");
                let d = Arc::clone(&self.inner);
                let m = {
                    let media = media.clone();
                    py.detach(move || d.to_markdown(&media))
                        .map_err(|e| error(py, e))?
                };
                write(&path, m.text.as_bytes())?;
                if !m.files.is_empty() {
                    let dir = path.with_file_name(&media);
                    std::fs::create_dir_all(&dir)
                        .map_err(|e| PyOSError::new_err(format!("{}: {e}", dir.display())))?;
                    for (name, data) in &m.files {
                        write(&dir.join(name), data)?;
                    }
                }
                Ok(())
            }
            _ => Err(PyValueError::new_err(format!(
                "{}: unknown format (use .pdf, .svg, .odt, .odp, .html, .epub, .md, .docx or .pptx)",
                path.display()
            ))),
        }
    }

    /// The SVG of the pages, for Jupyter.
    fn _repr_svg_(&self, py: Python<'_>) -> PyResult<String> {
        self.to_svg(py)
    }

    /// `to_png(page=0, dpi=150, alpha=False, crop=False)`: page `page`
    /// (from 0; negative from the end) as a PNG file, or every page, a
    /// list, if `page` is None. `alpha`: what the page does not paint is
    /// transparent instead of white; `crop`: the image is cut down to
    /// what the page paints, with a margin of 2 points.
    #[pyo3(signature = (page=Some(0), dpi=150.0, alpha=false, crop=false),
        text_signature = "(self, page=0, dpi=150.0, alpha=False, crop=False)")]
    fn to_png<'py>(
        &self,
        py: Python<'py>,
        page: Option<i64>,
        dpi: f64,
        alpha: bool,
        crop: bool,
    ) -> PyResult<Bound<'py, PyAny>> {
        let images = self.render(py, page, dpi, alpha, crop, |i| i.to_png())?;
        let mut out = Vec::with_capacity(images.len());
        for data in images {
            out.push(PyBytes::new(py, &data).into_any());
        }
        one_or_list(py, page, out)
    }

    /// `to_numpy(page=0, dpi=150, alpha=False, crop=False)`: page `page`
    /// as a numpy array of `uint8`, of shape (height, width, 3), or
    /// (height, width, 4) with `alpha`; a list of them for `page=None`
    /// (see `to_png`). Needs numpy.
    #[pyo3(signature = (page=Some(0), dpi=150.0, alpha=false, crop=false),
        text_signature = "(self, page=0, dpi=150.0, alpha=False, crop=False)")]
    fn to_numpy<'py>(
        &self,
        py: Python<'py>,
        page: Option<i64>,
        dpi: f64,
        alpha: bool,
        crop: bool,
    ) -> PyResult<Bound<'py, PyAny>> {
        let np = import(
            py,
            "numpy",
            "Document.to_numpy needs numpy: pip install numpy",
        )?;
        let images = self.render(py, page, dpi, alpha, crop, |i| Ok(pixels(i, alpha)))?;
        let kwargs = PyDict::new(py);
        kwargs.set_item("dtype", "uint8")?;
        let mut out = Vec::with_capacity(images.len());
        for (w, h, channels, data) in images {
            // A bytearray, so that the array is writable.
            let buf = PyByteArray::new(py, &data);
            let a = np.call_method("frombuffer", (buf,), Some(&kwargs))?;
            out.push(a.call_method1("reshape", ((h, w, channels),))?);
        }
        one_or_list(py, page, out)
    }

    /// `to_pil(page=0, dpi=150, alpha=False, crop=False)`: page `page` as
    /// a Pillow image, RGB, or RGBA with `alpha`; a list of them for
    /// `page=None` (see `to_png`). Needs Pillow.
    #[pyo3(signature = (page=Some(0), dpi=150.0, alpha=false, crop=false),
        text_signature = "(self, page=0, dpi=150.0, alpha=False, crop=False)")]
    fn to_pil<'py>(
        &self,
        py: Python<'py>,
        page: Option<i64>,
        dpi: f64,
        alpha: bool,
        crop: bool,
    ) -> PyResult<Bound<'py, PyAny>> {
        let pil = import(
            py,
            "PIL.Image",
            "Document.to_pil needs Pillow: pip install Pillow",
        )?;
        let images = self.render(py, page, dpi, alpha, crop, |i| Ok(pixels(i, alpha)))?;
        let mode = if alpha { "RGBA" } else { "RGB" };
        let mut out = Vec::with_capacity(images.len());
        for (w, h, _, data) in images {
            let data = PyBytes::new(py, &data);
            out.push(pil.call_method1("frombytes", (mode, (w, h), data))?);
        }
        one_or_list(py, page, out)
    }

    /// The first page as a PNG image at 96 dpi, for Jupyter (None if the
    /// document has no pages).
    fn _repr_png_<'py>(&self, py: Python<'py>) -> PyResult<Option<Bound<'py, PyBytes>>> {
        if self.inner.pages() == 0 {
            return Ok(None);
        }
        let d = Arc::clone(&self.inner);
        let data = py
            .detach(move || d.to_png(0, 96.0))
            .map_err(|e| error(py, e))?;
        Ok(Some(PyBytes::new(py, &data)))
    }

    /// The errors the build reported (the PDF was written all the same).
    #[getter]
    fn errors(&self) -> Vec<PyDiagnostic> {
        self.inner.errors().map(PyDiagnostic::from).collect()
    }

    /// The warnings the build reported.
    #[getter]
    fn warnings(&self) -> Vec<PyDiagnostic> {
        self.inner
            .diagnostics()
            .iter()
            .filter(|d| d.severity == retex::Severity::Warning)
            .map(PyDiagnostic::from)
            .collect()
    }

    /// The number of pages.
    #[getter]
    fn pages(&self) -> u32 {
        self.inner.pages()
    }

    /// The number of passes the build ran.
    #[getter]
    fn passes(&self) -> u32 {
        self.inner.passes()
    }

    /// How long the build took, in seconds.
    #[getter]
    fn seconds(&self) -> f64 {
        self.inner.seconds()
    }

    /// The log of the last pass.
    #[getter]
    fn log(&self) -> String {
        self.inner.log().to_owned()
    }

    /// Everything the build reported.
    #[getter]
    fn diagnostics(&self) -> Vec<PyDiagnostic> {
        self.inner
            .diagnostics()
            .iter()
            .map(PyDiagnostic::from)
            .collect()
    }

    fn __repr__(&self) -> String {
        let errors = self.inner.errors().count();
        format!(
            "<retex.Document: {} page{}, {} error{}>",
            self.inner.pages(),
            if self.inner.pages() == 1 { "" } else { "s" },
            errors,
            if errors == 1 { "" } else { "s" }
        )
    }
}

impl PyDocument {
    /// Page `page` (from 0, negative from the end), or every page if
    /// `None`, drawn and given to `f`, the GIL released.
    fn render<T: Send>(
        &self,
        py: Python<'_>,
        page: Option<i64>,
        dpi: f64,
        alpha: bool,
        crop: bool,
        f: impl Fn(retex::Image) -> Result<T, retex::Error> + Send + Sync,
    ) -> PyResult<Vec<T>> {
        let options = retex::RenderOptions::new()
            .dpi(dpi)
            .transparent(alpha)
            .crop(crop);
        let page = match page {
            None => None,
            Some(p) => {
                let pages = i64::from(self.inner.pages());
                let q = if p < 0 { p + pages } else { p };
                if q < 0 || q > i64::from(u32::MAX) {
                    return Err(PyIndexError::new_err(format!(
                        "no page {p}: the document has {pages} page{} (numbered from 0)",
                        if pages == 1 { "" } else { "s" }
                    )));
                }
                Some(q as u32)
            }
        };
        let d = Arc::clone(&self.inner);
        py.detach(move || match page {
            None => d.render_all(&options)?.into_iter().map(&f).collect(),
            Some(p) => Ok(vec![f(d.render_with(p, &options)?)?]),
        })
        .map_err(|e| error(py, e))
    }
}

/// The pixels of `image`: (width, height, channels, bytes), RGBA if
/// `alpha`, RGB on white otherwise.
fn pixels(image: retex::Image, alpha: bool) -> (u32, u32, u32, Vec<u8>) {
    if alpha {
        (image.width, image.height, 4, image.rgba)
    } else {
        (image.width, image.height, 3, image.rgb())
    }
}

/// The module `name`, imported; an `ImportError` saying `message` if it
/// is not installed.
fn import<'py>(py: Python<'py>, name: &str, message: &str) -> PyResult<Bound<'py, PyModule>> {
    py.import(name).map_err(|e| {
        if e.is_instance_of::<PyImportError>(py) {
            let err = PyImportError::new_err(message.to_owned());
            err.set_cause(py, Some(e));
            err
        } else {
            e
        }
    })
}

/// The one value of `values` if a page was asked for, a list otherwise.
fn one_or_list<'py>(
    py: Python<'py>,
    page: Option<i64>,
    values: Vec<Bound<'py, PyAny>>,
) -> PyResult<Bound<'py, PyAny>> {
    match (page, values.len()) {
        (Some(_), 1) => Ok(values.into_iter().next().expect("one value")),
        (Some(_), _) => Err(RetexError::new_err("internal error in retex: no image")),
        (None, _) => Ok(PyList::new(py, values)?.into_any()),
    }
}

/// The extension module.
#[pymodule]
fn _retex(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_class::<PyRetex>()?;
    m.add_class::<PyDocument>()?;
    m.add_class::<PyDiagnostic>()?;
    m.add("RetexError", m.py().get_type::<RetexError>())?;
    m.add("__version__", env!("CARGO_PKG_VERSION"))?;
    Ok(())
}

/// The options of `to_html` and `to_epub`.
fn web_options(
    layout: Option<&str>,
    css: Option<String>,
    page_references: Option<&str>,
) -> PyResult<retex::WebOptions> {
    let mut options = retex::WebOptions::new();
    options = match layout {
        None => options,
        Some("simple") => options.layout(retex::Layout::Simple),
        Some("accurate") => options.layout(retex::Layout::Accurate),
        Some(other) => {
            return Err(PyValueError::new_err(format!(
                "layout is \"simple\" or \"accurate\", not {other:?}"
            )));
        }
    };
    options = match page_references {
        None => options,
        Some("keep") => options.page_references(retex::PageReferences::Keep),
        Some("replace") => options.page_references(retex::PageReferences::Replace),
        Some(other) => {
            return Err(PyValueError::new_err(format!(
                "page_references is \"keep\" or \"replace\", not {other:?}"
            )));
        }
    };
    Ok(match css {
        Some(css) => options.css(css),
        None => options,
    })
}
