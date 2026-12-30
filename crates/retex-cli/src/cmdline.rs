//! The command line, parsed as `luatex` parses it (GNU `getopt_long`, as
//! observed): options start with one or two dashes; a value follows `=` or
//! is the next argument; an unambiguous prefix of an option name is
//! enough; an unknown option is reported and skipped; options end at `--`
//! or at the first argument that is not an option, and the remaining
//! arguments form the first input line.
//!
//! Every option `luatex --help` lists is accepted, plus the ones it accepts
//! without listing them (`-8bit`, `-etex`, `-translate-file`,
//! `-default-translate-file`, `-enable-write18`, `-disable-write18`) and
//! retex's own. Options with no meaning for retex (DVI page limits,
//! kpathsea debugging, `mktex` generation, sockets, …) are accepted and
//! ignored.

use retex_engine::error::Interaction;

/// What the program does.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    /// Typeset (the usual case).
    #[default]
    Typeset,
    /// `--credits`: print the credits and exit.
    Credits,
    /// `--luaonly`: run a Lua file (the first remaining argument) with the
    /// others as its `arg` table, then exit.
    LuaOnly,
    /// `--luaconly`: byte-compile Lua files (`luac`'s arguments), then exit.
    LuaCOnly,
    /// `--luahashchars`: print the bits used by Lua's string hashing.
    LuaHashChars,
    /// `retex profile`: typeset one pass with the profiler on.
    Profile,
    /// `retex explain`: describe control sequences at the start of the
    /// document.
    Explain,
}

/// The output format (`--output-format`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OutputFormat {
    /// DVI.
    Dvi,
    /// PDF.
    Pdf,
    /// One SVG document of all pages (retex's own; the PDF is converted).
    Svg,
    /// An OpenDocument presentation, a slide per page (retex's own; the
    /// PDF is converted).
    Odp,
    /// An OpenDocument text document, the text flowing (retex's own; the
    /// PDF is converted).
    Odt,
    /// An HTML document, the text flowing (retex's own; the PDF is
    /// converted).
    Html,
    /// An EPUB publication, the text flowing (retex's own; the PDF is
    /// converted).
    Epub,
    /// A Markdown document and its pictures (retex's own; the PDF is
    /// converted).
    Markdown,
    /// An Office Open XML text document (`.docx`), the text flowing
    /// (retex's own; the PDF is converted).
    Docx,
    /// An Office Open XML presentation (`.pptx`), a slide per beamer
    /// frame (retex's own; the PDF is converted).
    Pptx,
}

impl OutputFormat {
    /// Whether the PDF is converted by `retex-odf` (an OpenDocument file,
    /// HTML, EPUB, Markdown, DOCX or PPTX).
    pub fn is_odf(self) -> bool {
        matches!(
            self,
            OutputFormat::Odp
                | OutputFormat::Odt
                | OutputFormat::Html
                | OutputFormat::Epub
                | OutputFormat::Markdown
                | OutputFormat::Docx
                | OutputFormat::Pptx
        )
    }

    /// The extension of the output file.
    pub fn ext(self) -> &'static str {
        match self {
            OutputFormat::Dvi => "dvi",
            OutputFormat::Pdf => "pdf",
            OutputFormat::Svg => "svg",
            OutputFormat::Odp => "odp",
            OutputFormat::Odt => "odt",
            OutputFormat::Html => "html",
            OutputFormat::Epub => "epub",
            OutputFormat::Markdown => "md",
            OutputFormat::Docx => "docx",
            OutputFormat::Pptx => "pptx",
        }
    }
}

/// The values of `-output-format`, with what each writes, as
/// `--list-formats` prints them.
pub const OUTPUT_FORMATS: &[(&str, &str)] = &[
    ("pdf", "PDF (the default)"),
    ("pdf-x4", "PDF/X-4, for the press"),
    ("pdf-x1a", "PDF/X-1a, for the press"),
    (
        "pdf,pdf-x4",
        "the PDF and the PDF/X-4 (<job>.pdf-x4.pdf) at once",
    ),
    (
        "pdf,pdf-x1a",
        "the PDF and the PDF/X-1a (<job>.pdf-x1a.pdf) at once",
    ),
    ("pdf-ua", "an accessible PDF, as --accessible"),
    ("dvi", "DVI"),
    ("svg", "one SVG file holding all the pages"),
    ("odp", "an OpenDocument presentation (experimental)"),
    ("odt", "an OpenDocument text document (experimental)"),
    ("html", "one HTML file (experimental)"),
    ("epub", "an EPUB publication (experimental)"),
    ("md", "Markdown and a directory of pictures (experimental)"),
    (
        "docx",
        "an Office Open XML text document, as Word reads it (experimental)",
    ),
    (
        "pptx",
        "an Office Open XML presentation, as PowerPoint reads it (experimental)",
    ),
];

/// The text of `--list-formats`: one format a line, its name and what
/// it writes.
pub fn list_formats_text() -> String {
    let w = OUTPUT_FORMATS
        .iter()
        .map(|(n, _)| n.len())
        .max()
        .unwrap_or(0);
    OUTPUT_FORMATS
        .iter()
        .map(|(n, d)| format!("{n:<w$}  {d}\n"))
        .collect()
}

/// Parsed command-line arguments.
#[derive(Clone, Debug, Default)]
pub struct Args {
    /// A build of the library's ([`crate::Retex`]), not of the command
    /// line: no terminal output, the PDF kept whatever the format.
    pub embedded: bool,
    /// TeX code before the document: `--draft-images`
    /// ([`DRAFT_IMAGES`]), and `--prelude`, which only programs use.
    pub preludes: Vec<String>,
    /// Set to cancel the build (a library build's [`crate::CancelToken`]):
    /// no command-line option.
    pub cancel: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
    pub mode: Mode,
    pub ini: bool,
    pub interaction: Option<Interaction>,
    pub job_name: Option<String>,
    pub output_dir: Option<String>,
    pub fmt: Option<String>,
    pub file_line_error: bool,
    /// `-utc`: date the job in UTC instead of local time.
    pub utc: bool,
    /// `-shell-escape` (1), `-no-shell-escape` (0), `-shell-restricted` (2).
    pub shell_escape: Option<u8>,
    /// `--shell-in-process`: the restricted mode (2), with only the
    /// commands retex answers itself and no program (the embedding
    /// interface's default).
    pub shell_in_process: bool,
    /// `-halt-on-error`: stop at the first error.
    pub halt_on_error: bool,
    /// `-draftmode`: typeset, but write no PDF file.
    pub draftmode: bool,
    /// `-output-format`.
    pub output_format: Option<OutputFormat>,
    /// `--html-split`, `--html-assets` and `--html-raster-above`: how
    /// the HTML output is written.
    pub html: retex_odf::HtmlOptions,
    /// How the EPUB output is written.
    pub epub: retex_odf::EpubOptions,
    /// `--layout`: how much of the document's look the HTML and EPUB output
    /// keep (each has its own default).
    pub layout: Option<retex_odf::Layout>,
    /// `--page-references`: what becomes of references to pages in the
    /// HTML, EPUB and Markdown output (each has its own default).
    pub page_references: Option<retex_odf::PageReferences>,
    /// `--css`: the file of a style sheet for the HTML and EPUB output.
    pub css: Option<String>,
    /// `--overlays=slides`: in ODP and PPTX output, a slide per page of a
    /// beamer frame instead of one slide and its animations.
    pub overlay_slides: bool,
    /// `--formulas=pictures`: in ODT and DOCX output, formulas as pictures
    /// instead of formulas that the word processor edits.
    pub formula_pictures: bool,
    /// `-output-comment`: the DVI file's comment.
    pub output_comment: Option<String>,
    /// `-progname`: kpathsea's program name.
    pub progname: Option<String>,
    /// `-cnf-line`: extra configuration lines, in order.
    pub cnf_lines: Vec<String>,
    /// `-recorder`: write the `.fls` file of files read and written.
    pub recorder: bool,
    /// `-lua`: a Lua initialization script.
    pub lua_init: Option<String>,
    /// `-safer`: disable Lua functions that run programs or change files.
    pub safer: bool,
    /// `--socket` (true) or `--nosocket` (false): luasocket's `socket`
    /// when typesetting (otherwise with full shell escape only).
    pub socket: Option<bool>,
    /// `-synctex`: the initial `\synctex` value.
    pub synctex: Option<i64>,
    /// `--passes=N`: maximum number of passes (1 = classic behaviour).
    pub passes: Option<u32>,
    /// `--max-expansions=N`: the macro expansions without progress after
    /// which a pass stops (0: no limit).
    pub max_expansions: Option<u64>,
    /// `--compat=lualatex`: terminal output exactly as LuaTeX's.
    pub compat: bool,
    /// `--compat=pdftex` (or `pdflatex`): the pdfTeX identity, so far for
    /// IniTeX only (docs/design/pdftex-compat.md, phase 1).
    pub pdftex: bool,
    /// In the default mode, why the document runs in the pdfTeX identity
    /// (the signal [`crate::identity::choose`] found, located).
    pub chosen_identity: Option<String>,
    /// `-8bit`: in the pdfTeX identity, every byte prints as itself
    /// (without it, 32 to 126 do and the others print in `^^` notation).
    pub eight_bit: bool,
    /// `--tl=YEAR`: the TeX Live year, as given.
    pub tl: Option<String>,
    /// `--offline`: never download TeX Live packages.
    pub offline: bool,
    /// `--watch`: rebuild whenever an input file changes.
    pub watch: bool,
    /// `--force`: build even if the output is up to date (`uptodate.rs`).
    pub force: bool,
    /// `--serve`: `--watch` with builds requested on stdin (the worker's
    /// child process, see `serve.rs`).
    pub serve: bool,
    /// `--message-format`; `None`: as `-file-line-error` says.
    pub message_format: Option<crate::report::Format>,
    /// `--log-file`: where to write every message in full.
    pub log_file: Option<String>,
    /// `-q`, `--quiet`: errors only.
    pub quiet: bool,
    /// `--verbose`: every warning in full, the passes and the tools run.
    pub verbose: bool,
    /// `--hyperlinks`: when to make locations and files clickable.
    pub hyperlinks: crate::console::LinkChoice,
    /// `--hyperlink-format`: the URL of a location.
    pub hyperlink_format: Option<String>,
    /// `--color`: when to colour messages and reports.
    pub color: crate::console::ColorChoice,
    /// `--no-clear`: `--watch` keeps the previous builds' messages on
    /// the screen.
    pub no_clear: bool,
    /// `--notify`: with `--watch`, notify when the document's state
    /// changes.
    pub notify: bool,
    /// `--open`: open the PDF in the viewer after the first good build.
    pub open: bool,
    /// `--accessible`: a tagged PDF (PDF/UA-2) for a document that does not
    /// ask for one, and the accessibility checks.
    pub accessible: bool,
    /// `--output-format=pdf-x4` (or `pdf-x1a`): the PDF made a PDF/X for
    /// the press, of this variant (`x-4`, `x-1a`).
    pub pdfx: Option<String>,
    /// `-output-format=pdf,pdf-x4`: the PDF/X written as a second file,
    /// `NAME.pdf-x4.pdf`, next to the PDF for the screen.
    pub pdfx_separate: bool,
    /// `--output-intent=FILE.icc` or a registered name (`FOGRA39`): the
    /// PDF/X's output intent profile.
    pub output_intent: Option<String>,
    /// `--bleed=LENGTH`: the PDF/X's bleed, in PostScript points.
    pub bleed: Option<f64>,
    /// `--crop-marks`: crop marks on the PDF/X's pages.
    pub crop_marks: bool,
    /// `--no-black-overprint`: small black text and thin black lines of
    /// the PDF/X knock out instead of overprinting.
    pub no_black_overprint: bool,
    /// `--symbols`: with `--message-format=json`, a `symbols` record (the
    /// document's index, for the language server) after the last pass.
    pub symbols: bool,
    /// `--interactive`: stop at errors and ask, as TeX does on a terminal
    /// (`-interaction=errorstopmode`, except with `--watch`).
    pub interactive: bool,
    /// `--version`: print the version and exit.
    pub version: bool,
    /// `--help`: print the usage and exit.
    pub help: bool,
    /// `--list-formats`: print the output formats and exit.
    pub list_formats: bool,
    /// `--no-aux-dir`: write auxiliary files next to the document, as
    /// LuaTeX does, instead of under `.retex/`.
    pub no_aux_dir: bool,
    /// `--no-latexmkrc`: leave out the `latexmkrc` next to the document
    /// (its `$makeindex`).
    pub no_latexmkrc: bool,
    /// `--texinputs=PATH`: the search path of TeX's input files for this
    /// build, in kpathsea's syntax, in place of the `TEXINPUTS` of the
    /// environment.
    pub texinputs: Option<String>,
    /// `--stacks=FILE` (`retex profile`): write the samples as collapsed
    /// stacks.
    pub stacks: Option<String>,
    /// The control sequences `retex explain` describes (without the
    /// backslash).
    pub explain: Vec<String>,
    /// Problems with the command line that do not stop the run (unknown
    /// options), as `luatex` reports them.
    pub warnings: Vec<String>,
    pub rest: Vec<String>,
}

/// Whether an option takes a value.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Arg {
    No,
    Required,
}

/// The options: (name, value).
const OPTIONS: &[(&str, Arg)] = &[
    // luatex --help
    ("cnf-line", Arg::Required),
    ("credits", Arg::No),
    ("debug-format", Arg::No),
    ("draftmode", Arg::No),
    ("check-dvi-total-pages", Arg::No),
    ("no-check-dvi-total-pages", Arg::No),
    ("file-line-error", Arg::No),
    ("no-file-line-error", Arg::No),
    ("file-line-error-style", Arg::No),
    ("no-file-line-error-style", Arg::No),
    ("fmt", Arg::Required),
    ("halt-on-error", Arg::No),
    ("help", Arg::No),
    ("ini", Arg::No),
    ("interaction", Arg::Required),
    ("jobname", Arg::Required),
    ("kpathsea-debug", Arg::Required),
    ("lua", Arg::Required),
    ("luadebug", Arg::No),
    ("mktex", Arg::Required),
    ("no-mktex", Arg::Required),
    ("nosocket", Arg::No),
    ("no-socket", Arg::No),
    ("socket", Arg::No),
    ("output-comment", Arg::Required),
    ("output-directory", Arg::Required),
    ("prelude", Arg::Required),
    ("output-format", Arg::Required),
    ("layout", Arg::Required),
    ("css", Arg::Required),
    ("page-references", Arg::Required),
    ("html-split", Arg::Required),
    ("html-assets", Arg::Required),
    ("html-raster-above", Arg::Required),
    ("progname", Arg::Required),
    ("recorder", Arg::No),
    ("safer", Arg::No),
    ("shell-escape", Arg::No),
    ("no-shell-escape", Arg::No),
    ("shell-restricted", Arg::No),
    ("shell-in-process", Arg::No),
    ("synctex", Arg::Required),
    ("utc", Arg::No),
    ("version", Arg::No),
    ("luaonly", Arg::No),
    ("luaconly", Arg::No),
    ("luahashchars", Arg::No),
    // Accepted by luatex without being listed.
    ("8bit", Arg::No),
    ("etex", Arg::No),
    ("translate-file", Arg::Required),
    ("default-translate-file", Arg::Required),
    ("enable-write18", Arg::No),
    ("disable-write18", Arg::No),
    // retex's own.
    ("compat", Arg::Required),
    ("passes", Arg::Required),
    ("max-expansions", Arg::Required),
    ("watch", Arg::No),
    ("force", Arg::No),
    ("serve", Arg::No),
    ("interactive", Arg::No),
    ("no-clear", Arg::No),
    ("notify", Arg::No),
    ("open", Arg::No),
    ("accessible", Arg::No),
    ("output-intent", Arg::Required),
    ("bleed", Arg::Required),
    ("crop-marks", Arg::No),
    ("no-black-overprint", Arg::No),
    ("overlays", Arg::Required),
    ("formulas", Arg::Required),
    ("symbols", Arg::No),
    ("color", Arg::Required),
    ("hyperlinks", Arg::Required),
    ("hyperlink-format", Arg::Required),
    ("quiet", Arg::No),
    ("message-format", Arg::Required),
    ("log-file", Arg::Required),
    ("verbose", Arg::No),
    ("no-aux-dir", Arg::No),
    ("no-latexmkrc", Arg::No),
    ("texinputs", Arg::Required),
    ("stacks", Arg::Required),
    ("tl", Arg::Required),
    ("offline", Arg::No),
    ("list-formats", Arg::No),
    ("draft-images", Arg::No),
];

/// The prelude of `--draft-images` ([`crate::Retex::draft_images`]):
/// graphicx's `draft` option, so that images are framed boxes with their
/// names.
pub const DRAFT_IMAGES: &str = "\\PassOptionsToPackage{draft}{graphicx}";

/// The option named `key`: an exact name, or the only one it is a prefix
/// of. `-h` is `--help` and `-v` is `--version`, as everyone types them
/// (prefixes of `--halt-on-error` and `--verbose` too).
fn lookup(key: &str) -> Result<(&'static str, Arg), String> {
    if let Some(&o) = OPTIONS.iter().find(|(n, _)| *n == key) {
        return Ok(o);
    }
    match key {
        "h" => return Ok(("help", Arg::No)),
        "v" => return Ok(("version", Arg::No)),
        // LuaTeX's `-draftmode`, as before `--draft-images`.
        "dra" | "draf" | "draft" => return Ok(("draftmode", Arg::No)),
        _ => {}
    }
    let matches: Vec<_> = OPTIONS.iter().filter(|(n, _)| n.starts_with(key)).collect();
    match matches.as_slice() {
        [o] => Ok(**o),
        [] => Err("unrecognized".to_owned()),
        _ => Err(format!(
            "ambiguous; possibilities: {}",
            matches
                .iter()
                .map(|(n, _)| format!("'--{n}'"))
                .collect::<Vec<_>>()
                .join(" ")
        )),
    }
}

/// Whether retex runs under the name of a TeX program (`lualatex`,
/// `luatex`, `pdflatex`, `pdftex`, through a link), which gives the
/// program's own behaviour: a single pass, its terminal output.
pub fn tex_program(invoked_as: &str) -> bool {
    invoked_as.starts_with("lua") || pdftex_program(invoked_as).is_some()
}

/// The format of a pdfTeX program name: `pdflatex` for `pdflatex`,
/// `pdftex` for `pdftex` (with an `.exe` suffix on Windows).
pub fn pdftex_program(invoked_as: &str) -> Option<&'static str> {
    match invoked_as.strip_suffix(".exe").unwrap_or(invoked_as) {
        "pdflatex" => Some("pdflatex"),
        "pdftex" => Some("pdftex"),
        _ => None,
    }
}

/// The subcommand of `raw`, the arguments after the program name, which
/// it removes: `profile` or `explain` followed by more arguments, when
/// retex runs under its own name (`invoked_as`). Under another name
/// (`lualatex profile`), or alone, the word is the first input line.
pub fn subcommand(raw: &mut Vec<String>, invoked_as: &str) -> Option<Mode> {
    if tex_program(invoked_as) || raw.len() < 2 {
        return None;
    }
    let mode = match raw[0].as_str() {
        "profile" => Mode::Profile,
        "explain" => Mode::Explain,
        _ => return None,
    };
    raw.remove(0);
    Some(mode)
}

/// Parses the arguments after the program name. Errors are bad values of
/// known options (an unknown interaction mode, a non-number for
/// `--passes`); unknown options are only warnings.
pub fn parse_args(raw: impl Iterator<Item = String>) -> Result<Args, String> {
    let mut a = Args::default();
    let mut raw = raw.peekable();
    while let Some(arg) = raw.next() {
        if arg == "--" {
            a.rest.extend(raw.by_ref());
            break;
        }
        if !arg.starts_with('-') || arg == "-" {
            a.rest.push(arg);
            a.rest.extend(raw.by_ref());
            break;
        }
        let opt = arg.strip_prefix("--").unwrap_or(&arg[1..]);
        let (key, inline) = match opt.split_once('=') {
            Some((k, v)) => (k, Some(v.to_owned())),
            None => (opt, None),
        };
        let (name, kind) = match lookup(key) {
            Ok(o) => o,
            Err(why) if why == "unrecognized" => {
                a.warnings.push(format!("unrecognized option '{arg}'"));
                continue;
            }
            Err(why) => {
                a.warnings.push(format!("option '{arg}' is {why}"));
                continue;
            }
        };
        let value = match (kind, inline) {
            (Arg::No, Some(_)) => {
                a.warnings
                    .push(format!("option '--{name}' doesn't allow an argument"));
                continue;
            }
            (Arg::No, None) => None,
            (Arg::Required, Some(v)) => Some(v),
            (Arg::Required, None) => match raw.next() {
                Some(v) => Some(v),
                None => {
                    a.warnings
                        .push(format!("option '--{name}' requires an argument"));
                    continue;
                }
            },
        };
        apply(&mut a, name, value)?;
        // The arguments after `--luaonly` and `--luaconly` belong to the
        // script or to luac.
        if matches!(a.mode, Mode::LuaOnly | Mode::LuaCOnly) {
            a.rest.extend(raw.by_ref());
            break;
        }
    }
    web_options(&mut a)?;
    Ok(a)
}

/// `--layout`, `--css` and `--page-references`, for the formats that have them.
fn web_options(a: &mut Args) -> Result<(), String> {
    let given = [
        ("--layout", a.layout.is_some()),
        ("--css", a.css.is_some()),
        ("--page-references", a.page_references.is_some()),
    ];
    let Some((option, _)) = given.into_iter().find(|(_, given)| *given) else {
        return Ok(());
    };
    match a.output_format {
        Some(OutputFormat::Html | OutputFormat::Epub) => {}
        Some(OutputFormat::Markdown) if option == "--page-references" => {}
        _ if option == "--page-references" => {
            return Err(format!(
                "{option} is for the HTML, EPUB and Markdown output \
                 (--output-format=html, epub or md)"
            ));
        }
        _ => {
            return Err(format!(
                "{option} is for the HTML and EPUB output (--output-format=html or epub)"
            ));
        }
    }
    if let Some(layout) = a.layout {
        (a.html.layout, a.epub.layout) = (layout, layout);
    }
    if let Some(pages) = a.page_references {
        (a.html.page_references, a.epub.page_references) = (Some(pages), pages);
    }
    if let Some(file) = &a.css {
        let css = std::fs::read_to_string(file).map_err(|e| format!("--css: {file}: {e}"))?;
        (a.html.css, a.epub.css) = (Some(css.clone()), Some(css));
    }
    Ok(())
}

/// The PDF/X variant of output format `f` (`pdf-x4` gives `x4`).
fn pdfx_variant(f: &str) -> Option<String> {
    f.strip_prefix("pdf")
        .and_then(retex_pdfx::Variant::parse)
        .map(|_| f["pdf".len()..].trim_start_matches(['-', '/']).to_owned())
}

/// A length such as `3mm`, `0.125in` or `9pt`, in PostScript points
/// (TeX's units: `pt` is 1/72.27 in, `bp` 1/72 in).
pub fn length(s: &str) -> Result<f64, String> {
    let s = s.trim();
    let at = s
        .find(|c: char| !(c.is_ascii_digit() || c == '.' || c == '-' || c == '+'))
        .ok_or_else(|| format!("'{s}' has no unit (mm, cm, in, pt, bp)"))?;
    let (n, unit) = s.split_at(at);
    let n: f64 = n.parse().map_err(|_| format!("'{s}' is not a length"))?;
    let per = match unit.trim() {
        "mm" => 72.0 / 25.4,
        "cm" => 72.0 / 2.54,
        "in" => 72.0,
        "bp" => 1.0,
        "pt" => 72.0 / 72.27,
        "pc" => 12.0 * 72.0 / 72.27,
        u => return Err(format!("unknown unit '{u}' (mm, cm, in, pt, bp)")),
    };
    if !(0.0..=100.0 * 72.0 / 25.4).contains(&(n * per)) {
        return Err(format!("'{s}' is out of range (0 to 100 mm)"));
    }
    Ok(n * per)
}

/// A size in bytes such as `500k`, `2M` or `20000` (k and M in powers
/// of ten), or `none` (no limit).
pub fn byte_size(s: &str) -> Result<usize, String> {
    let s = s.trim();
    if s == "none" {
        return Ok(usize::MAX);
    }
    let (n, per) = match s.char_indices().last() {
        Some((i, 'k' | 'K')) => (&s[..i], 1_000.0),
        Some((i, 'M')) => (&s[..i], 1_000_000.0),
        _ => (s, 1.0),
    };
    let n: f64 = n
        .trim()
        .parse()
        .map_err(|_| format!("'{s}' is not a size (500k, 2M, none)"))?;
    if !(0.0..1e15).contains(&n) {
        return Err(format!("'{s}' is out of range"));
    }
    Ok((n * per).round() as usize)
}

/// Records option `name` with its value.
fn apply(a: &mut Args, name: &str, value: Option<String>) -> Result<(), String> {
    let v = || value.clone().unwrap_or_default();
    match name {
        "ini" => a.ini = true,
        "version" => a.version = true,
        "help" => a.help = true,
        "list-formats" => a.list_formats = true,
        "credits" => a.mode = Mode::Credits,
        "luaonly" => a.mode = Mode::LuaOnly,
        "luaconly" => a.mode = Mode::LuaCOnly,
        "luahashchars" => a.mode = Mode::LuaHashChars,
        "watch" => a.watch = true,
        "serve" => {
            a.serve = true;
            a.watch = true;
        }
        "interactive" => a.interactive = true,
        "no-clear" => a.no_clear = true,
        "notify" => a.notify = true,
        "open" => a.open = true,
        "accessible" => a.accessible = true,
        "output-intent" => a.output_intent = Some(v()),
        "bleed" => a.bleed = Some(length(&v()).map_err(|e| format!("--bleed: {e}"))?),
        "crop-marks" => a.crop_marks = true,
        "no-black-overprint" => a.no_black_overprint = true,
        "overlays" => {
            a.overlay_slides = match v().as_str() {
                "slides" => true,
                "animations" => false,
                other => {
                    return Err(format!(
                        "--overlays={other}: slides or animations (the default)"
                    ));
                }
            }
        }
        "formulas" => {
            a.formula_pictures = match v().as_str() {
                "pictures" => true,
                "editable" => false,
                other => {
                    return Err(format!(
                        "--formulas={other}: editable (the default) or pictures"
                    ));
                }
            }
        }
        "symbols" => a.symbols = true,
        "force" => a.force = true,
        "quiet" => a.quiet = true,
        "message-format" => {
            use crate::report::Format;
            a.message_format = Some(match v().as_str() {
                "human" => Format::Human,
                "short" => Format::Short,
                "json" => Format::Json,
                other => {
                    return Err(format!(
                        "--message-format takes human, short or json, not {other:?}"
                    ));
                }
            })
        }
        "log-file" => {
            let file = v();
            // (`--log-file paper.tex`, the file's name left out.)
            if file.is_empty() || file.to_ascii_lowercase().ends_with(".tex") {
                return Err(format!(
                    "--log-file takes the name of the file to write the messages to, not {file:?}"
                ));
            }
            a.log_file = Some(file);
        }
        "verbose" => a.verbose = true,
        "hyperlinks" => {
            use crate::console::LinkChoice;
            a.hyperlinks = match v().as_str() {
                "auto" => LinkChoice::Auto,
                "always" => LinkChoice::Always,
                "never" => LinkChoice::Never,
                other => {
                    return Err(format!(
                        "--hyperlinks takes auto, always or never, not {other:?}"
                    ));
                }
            }
        }
        "hyperlink-format" => a.hyperlink_format = value,
        "color" => {
            use crate::console::ColorChoice;
            a.color = match v().as_str() {
                "auto" => ColorChoice::Auto,
                "always" => ColorChoice::Always,
                "never" => ColorChoice::Never,
                other => {
                    return Err(format!(
                        "--color takes auto, always or never, not {other:?}"
                    ));
                }
            }
        }
        "no-aux-dir" => a.no_aux_dir = true,
        "no-latexmkrc" => a.no_latexmkrc = true,
        "texinputs" => a.texinputs = value,
        "stacks" => a.stacks = value,
        "tl" => a.tl = value,
        "offline" => a.offline = true,
        "compat" => match v().as_str() {
            "lualatex" | "luatex" => a.compat = true,
            "pdflatex" | "pdftex" => {
                a.compat = true;
                a.pdftex = true;
            }
            other => {
                return Err(format!(
                    "unknown compatibility mode {other:?} (known: lualatex, pdflatex)"
                ));
            }
        },
        "interaction" => {
            a.interaction = Some(match v().as_str() {
                "batchmode" => Interaction::Batch,
                "nonstopmode" => Interaction::NonStop,
                "scrollmode" => Interaction::Scroll,
                "errorstopmode" => Interaction::ErrorStop,
                other => return Err(format!("bad interaction mode {other:?}")),
            })
        }
        "jobname" => a.job_name = value,
        "output-directory" => a.output_dir = value,
        // TeX code before the document (the worker's draft images): not
        // in the help, for programs.
        "prelude" => a.preludes.extend(value),
        "fmt" => a.fmt = value,
        "passes" => {
            a.passes = Some(v().parse().map_err(|_| "--passes needs a number")?);
        }
        "max-expansions" => {
            a.max_expansions = Some(v().parse().map_err(|_| "--max-expansions needs a number")?);
        }
        "file-line-error" | "file-line-error-style" => a.file_line_error = true,
        "no-file-line-error" | "no-file-line-error-style" => a.file_line_error = false,
        "utc" => a.utc = true,
        "8bit" => a.eight_bit = true,
        "shell-escape" | "enable-write18" => a.shell_escape = Some(1),
        "no-shell-escape" | "disable-write18" => a.shell_escape = Some(0),
        "shell-restricted" => {
            a.shell_escape = Some(2);
            a.shell_in_process = false;
        }
        "shell-in-process" => {
            a.shell_escape = Some(2);
            a.shell_in_process = true;
        }
        "halt-on-error" => a.halt_on_error = true,
        "draftmode" => a.draftmode = true,
        "draft-images" => a.preludes.push(DRAFT_IMAGES.to_owned()),
        "output-format" => {
            let v = v();
            let formats: Vec<&str> = v.split(',').map(str::trim).collect();
            if formats.len() > 1 {
                // The PDF for the screen and a PDF/X, from one build.
                let x = match formats.as_slice() {
                    ["pdf", x] | [x, "pdf"] => pdfx_variant(x),
                    _ => None,
                };
                let Some(x) = x else {
                    return Err(format!(
                        "-output-format={v}: only pdf and a PDF/X can be combined, \
                         as in -output-format=pdf,pdf-x4"
                    ));
                };
                a.pdfx = Some(x);
                a.pdfx_separate = true;
                a.output_format = Some(OutputFormat::Pdf);
                return Ok(());
            }
            a.output_format = Some(match v.as_str() {
                "dvi" => OutputFormat::Dvi,
                "pdf" => OutputFormat::Pdf,
                "svg" => OutputFormat::Svg,
                "odp" => OutputFormat::Odp,
                "odt" => OutputFormat::Odt,
                "html" => OutputFormat::Html,
                "epub" => OutputFormat::Epub,
                "md" | "markdown" => OutputFormat::Markdown,
                "docx" => OutputFormat::Docx,
                "pptx" => OutputFormat::Pptx,
                // PDF for the press, and accessible PDF: PDF all the same.
                f if pdfx_variant(f).is_some() => {
                    a.pdfx = pdfx_variant(f);
                    OutputFormat::Pdf
                }
                "pdf-ua" | "pdf/ua" | "pdfua" => {
                    a.accessible = true;
                    OutputFormat::Pdf
                }
                // luatex: "bad output format" and PDF.
                other => {
                    a.warnings.push(format!("bad output format '{other}'"));
                    OutputFormat::Pdf
                }
            })
        }
        "layout" => {
            a.layout = Some(match v().as_str() {
                "simple" => retex_odf::Layout::Simple,
                "accurate" => retex_odf::Layout::Accurate,
                other => {
                    return Err(format!("--layout takes simple or accurate, not {other:?}"));
                }
            })
        }
        "css" => a.css = value,
        "page-references" => {
            a.page_references = Some(match v().as_str() {
                "keep" => retex_odf::PageReferences::Keep,
                "replace" => retex_odf::PageReferences::Replace,
                other => {
                    return Err(format!(
                        "--page-references takes keep or replace, not {other:?}"
                    ));
                }
            })
        }
        "html-split" => {
            a.html.split = match v().as_str() {
                "none" => retex_odf::HtmlSplit::None,
                "chapter" => retex_odf::HtmlSplit::Chapter,
                "section" => retex_odf::HtmlSplit::Section,
                other => {
                    return Err(format!(
                        "--html-split takes none, chapter or section, not {other:?}"
                    ));
                }
            }
        }
        "html-assets" => {
            a.html.files = match v().as_str() {
                "inline" => false,
                "files" => true,
                other => {
                    return Err(format!(
                        "--html-assets takes inline or files, not {other:?}"
                    ));
                }
            }
        }
        "html-raster-above" => {
            a.html.raster_above =
                byte_size(&v()).map_err(|e| format!("--html-raster-above: {e}"))?;
        }
        "output-comment" => a.output_comment = value,
        "progname" => a.progname = value,
        "cnf-line" => a.cnf_lines.push(v()),
        "recorder" => a.recorder = true,
        "lua" => a.lua_init = value,
        "safer" => a.safer = true,
        "socket" => a.socket = Some(true),
        "nosocket" | "no-socket" => a.socket = Some(false),
        "synctex" => a.synctex = Some(v().trim().parse().unwrap_or(0)),
        // No effect in retex: DVI page limits, format and path debugging,
        // mktex generation, the Lua debug library (always
        // loaded), 8-bit and encoding settings of other engines.
        _ => {}
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Args {
        parse_args(args.iter().map(|s| (*s).to_owned())).unwrap()
    }

    #[test]
    fn luatex_style_options() {
        let a = parse(&[
            "-ini",
            "-utc",
            "--interaction=nonstopmode",
            "-jobname=x",
            "\\input",
            "f",
        ]);
        assert!(a.ini);
        assert!(a.utc);
        assert_eq!(a.interaction, Some(Interaction::NonStop));
        assert_eq!(a.job_name.as_deref(), Some("x"));
        assert_eq!(a.rest, vec!["\\input", "f"]);
    }

    #[test]
    fn values_prefixes_and_unknown_options() {
        // A value may be the next argument; a unique prefix is enough.
        let a = parse(&["--jobname", "foo", "--job=bar", "-halt", "--bogus", "t.tex"]);
        assert_eq!(a.job_name.as_deref(), Some("bar"));
        assert!(a.halt_on_error);
        assert_eq!(a.warnings, vec!["unrecognized option '--bogus'"]);
        assert_eq!(a.rest, vec!["t.tex"]);
        // Ambiguous prefixes and misplaced values are reported and skipped.
        let a = parse(&["--o=x", "-ini=1", "t"]);
        assert!(a.warnings[0].starts_with("option '--o=x' is ambiguous"));
        assert_eq!(a.warnings[1], "option '--ini' doesn't allow an argument");
        assert!(!a.ini);
        // luac's options after --luaconly are not ours.
        let a = parse(&["--luaconly", "-s", "-o", "x.luc", "f.lua"]);
        assert_eq!(a.mode, Mode::LuaCOnly);
        assert_eq!(a.rest, vec!["-s", "-o", "x.luc", "f.lua"]);
        assert!(a.warnings.is_empty());
        // Options end at `--` and at the first non-option.
        let a = parse(&["--", "-ini"]);
        assert_eq!(a.rest, vec!["-ini"]);
        let a = parse(&["t.tex", "--jobname=late"]);
        assert_eq!(a.job_name, None);
        assert_eq!(a.rest, vec!["t.tex", "--jobname=late"]);
    }

    #[test]
    fn shell_escape_modes() {
        // `--shell-in-process` (the library's and the browser's) is an
        // option, not an unrecognized one (#102).
        let a = parse(&["--shell-in-process", "t.tex"]);
        assert!(a.warnings.is_empty());
        assert_eq!(a.shell_escape, Some(2));
        assert!(a.shell_in_process);
        let a = parse(&["--shell-in-process", "-shell-restricted", "t.tex"]);
        assert_eq!(a.shell_escape, Some(2));
        assert!(!a.shell_in_process);
    }

    #[test]
    fn listed_formats_are_accepted() {
        assert!(parse(&["--list-formats"]).list_formats);
        assert!(parse(&["--list"]).list_formats);
        for (name, _) in OUTPUT_FORMATS {
            let a = parse(&[&format!("-output-format={name}"), "t"]);
            assert!(a.warnings.is_empty(), "{name}: {:?}", a.warnings);
            assert!(a.output_format.is_some(), "{name}");
        }
        let text = list_formats_text();
        assert_eq!(text.lines().count(), OUTPUT_FORMATS.len());
        assert!(
            text.starts_with("pdf          PDF (the default)\n"),
            "{text}"
        );
    }

    #[test]
    fn draft_images() {
        let a = parse(&["--draft-images", "t"]);
        assert_eq!(a.preludes, vec![DRAFT_IMAGES]);
        assert!(!a.draftmode);
        // Prefixes of both options are LuaTeX's `-draftmode`.
        let a = parse(&["-draft", "t"]);
        assert!(a.draftmode && a.preludes.is_empty() && a.warnings.is_empty());
        assert_eq!(parse(&["--draft-i", "t"]).preludes.len(), 1);
    }

    #[test]
    fn short_options() {
        assert!(parse(&["-h"]).help);
        assert!(parse(&["-v"]).version);
        assert!(parse(&["-q", "t"]).quiet);
        assert!(parse(&["--verb", "t"]).verbose);
        assert!(parse(&["--vers"]).version);
        assert!(parse(&["-halt", "t"]).halt_on_error);
    }

    #[test]
    fn texlive_year() {
        assert_eq!(parse(&["--tl=2025", "t"]).tl.as_deref(), Some("2025"));
        assert_eq!(parse(&["-tl", "2026", "t"]).tl.as_deref(), Some("2026"));
        // `-translate-file` still takes its unambiguous prefix.
        assert!(parse(&["-tr", "x", "t"]).warnings.is_empty());
    }

    #[test]
    fn colors() {
        use crate::console::ColorChoice;
        assert_eq!(parse(&["t"]).color, ColorChoice::Auto);
        assert_eq!(parse(&["--color=always", "t"]).color, ColorChoice::Always);
        assert_eq!(parse(&["--color", "never", "t"]).color, ColorChoice::Never);
        assert!(parse_args(["--color=sometimes".to_owned()].into_iter()).is_err());
    }

    #[test]
    fn subcommands() {
        let raw = |a: &[&str]| a.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        let mut r = raw(&["profile", "--stacks=s.txt", "doc.tex"]);
        assert_eq!(subcommand(&mut r, "retex"), Some(Mode::Profile));
        assert_eq!(r, raw(&["--stacks=s.txt", "doc.tex"]));
        let a = parse_args(r.into_iter()).unwrap();
        assert_eq!(a.stacks.as_deref(), Some("s.txt"));
        assert_eq!(a.rest, vec!["doc.tex"]);
        let mut r = raw(&["explain", "\\section"]);
        assert_eq!(subcommand(&mut r, "retex"), Some(Mode::Explain));
        assert_eq!(r, raw(&["\\section"]));
        // Alone, or under LuaTeX's names, the word is a document.
        let mut r = raw(&["profile"]);
        assert_eq!(subcommand(&mut r, "retex"), None);
        let mut r = raw(&["profile", "x"]);
        assert_eq!(subcommand(&mut r, "lualatex"), None);
        assert_eq!(r, raw(&["profile", "x"]));
    }

    #[test]
    fn every_luatex_option_is_accepted() {
        for o in [
            "-cnf-line=x=1",
            "-debug-format",
            "-draftmode",
            "-check-dvi-total-pages",
            "-no-check-dvi-total-pages",
            "-file-line-error-style",
            "-no-file-line-error-style",
            "-kpathsea-debug=0",
            "-lua=init.lua",
            "-luadebug",
            "-mktex=tfm",
            "-no-mktex=tfm",
            "-nosocket",
            "-no-socket",
            "-socket",
            "-output-comment=x",
            "-output-format=dvi",
            "-progname=foo",
            "-recorder",
            "-safer",
            "-synctex=1",
            "-8bit",
            "-etex",
            "-translate-file=x",
            "-default-translate-file=x",
            "-enable-write18",
            "-disable-write18",
        ] {
            let a = parse(&[o, "t.tex"]);
            assert!(a.warnings.is_empty(), "{o}: {:?}", a.warnings);
            assert_eq!(a.rest, vec!["t.tex"], "{o}");
        }
        let a = parse(&["-enable-write18", "-output-format=dvi", "-synctex=-1"]);
        assert_eq!(a.shell_escape, Some(1));
        assert_eq!(a.output_format, Some(OutputFormat::Dvi));
        assert_eq!(a.synctex, Some(-1));
    }

    #[test]
    fn pdfx_options() {
        let a = parse(&[
            "-output-format=pdf-x4",
            "--bleed=3mm",
            "--crop-marks",
            "t.tex",
        ]);
        assert_eq!(a.pdfx.as_deref(), Some("x4"));
        assert!(!a.pdfx_separate && a.crop_marks);
        assert!((a.bleed.unwrap() - 8.50394).abs() < 1e-4);
        let a = parse(&["-output-format=pdf,pdf-x1a", "t.tex"]);
        assert_eq!(a.pdfx.as_deref(), Some("x1a"));
        assert!(a.pdfx_separate);
        assert_eq!(a.output_format, Some(OutputFormat::Pdf));
        let a = parse(&["-output-format=pdf-x4,pdf", "t.tex"]);
        assert!(a.pdfx_separate);
        let bad = |v: &[&str]| parse_args(v.iter().map(|s| (*s).to_owned())).is_err();
        assert!(bad(&["-output-format=pdf,svg"]));
        assert!(bad(&["-output-format=pdf,pdf-x4,pdf-x1a"]));
        assert!(bad(&["--bleed=3"]));
        assert!(bad(&["--bleed=3furlongs"]));
        assert_eq!(length("0.125in"), Ok(9.0));
        assert_eq!(length("72.27pt"), Ok(72.0));
    }

    #[test]
    fn html_options() {
        let a = parse(&[
            "--html-split=chapter",
            "--html-assets=files",
            "--html-raster-above=2M",
            "t.tex",
        ]);
        assert_eq!(a.html.split, retex_odf::HtmlSplit::Chapter);
        assert!(a.html.files);
        assert_eq!(a.html.raster_above, 2_000_000);
        assert_eq!(parse(&["t.tex"]).html.raster_above, 500_000);
        assert_eq!(byte_size("500k"), Ok(500_000));
        assert_eq!(byte_size("none"), Ok(usize::MAX));
        let bad = |args: &[&str]| parse_args(args.iter().map(|s| (*s).to_owned())).is_err();
        assert!(bad(&["--html-split=page"]));
        assert!(bad(&["--html-assets=cdn"]));
        assert!(bad(&["--html-raster-above=big"]));
    }

    #[test]
    fn formulas_option() {
        assert!(!parse(&["-output-format=docx", "t.tex"]).formula_pictures);
        assert!(!parse(&["--formulas=editable", "t.tex"]).formula_pictures);
        assert!(parse(&["--formulas=pictures", "t.tex"]).formula_pictures);
        assert!(parse_args(["--formulas=images".to_owned()].into_iter()).is_err());
    }

    #[test]
    fn overlays_option() {
        assert!(!parse(&["t.tex"]).overlay_slides);
        assert!(parse(&["--overlays=slides", "-output-format=pptx", "t.tex"]).overlay_slides);
        assert!(!parse(&["--overlays=animations", "t.tex"]).overlay_slides);
        assert!(parse_args(["--overlays=pages".to_owned()].into_iter()).is_err());
    }

    #[test]
    fn layout_options() {
        use retex_odf::Layout;
        let a = parse(&["-output-format=html", "t.tex"]);
        assert_eq!(a.html.layout, Layout::Accurate);
        assert_eq!(a.epub.layout, Layout::Simple);
        let a = parse(&["--layout=accurate", "-output-format=epub", "t.tex"]);
        assert_eq!(a.epub.layout, Layout::Accurate);
        for bad in [
            &["--layout=simple", "t.tex"][..],
            &["--layout=simple", "-output-format=odt", "t.tex"],
            &["--layout=exact", "-output-format=html", "t.tex"],
            &["--page-references=no", "-output-format=html", "t.tex"],
            &["--page-references=keep", "t.tex"],
            &["--page-references=keep", "-output-format=odt", "t.tex"],
            &[
                "--css=x",
                "--page-references=keep",
                "-output-format=md",
                "t.tex",
            ],
            &["--css=/nonexistent.css", "-output-format=html", "t.tex"],
        ] {
            assert!(parse_args(bad.iter().map(|s| (*s).to_owned())).is_err());
        }
    }
}
