//! Turning TeX's and LaTeX's messages into diagnostics that say what is
//! wrong and how to fix it (default output mode).
//!
//! The engine records what TeX and LaTeX report, with the source location
//! and a few facts (similar command names, the token of a "Missing $").
//! The rules here rewrite well-known situations: they name the actual
//! problem, explain it in the notes, and give concrete help, using what
//! retex can find out (the document's source, files in the project,
//! package names). They also drop the follow-on errors that only repeat a
//! failure already reported (the errors inside an unknown environment, the
//! "Emergency stop" after LaTeX asked for a missing file's name).

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use retex_engine::diag::{Diagnostic, Fix, Severity};
use retex_lsp::lint::TitleCase;
use retex_lsp::scan::code_of;

/// The document named on the command line, if any.
static MAIN_FILE: Mutex<Option<String>> = Mutex::new(None);

/// The document named on the command line, if any.
pub fn main_file_name() -> Option<String> {
    MAIN_FILE.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// Sets the document the rules look at when a message has no location.
/// The library sets it for each build.
pub fn set_main_file(name: &str) {
    *MAIN_FILE.lock().unwrap_or_else(|e| e.into_inner()) = Some(name.to_owned());
}

/// The output directory given on the command line, where TeX also looks
/// for the files it reads.
static OUTPUT_DIR: Mutex<Option<String>> = Mutex::new(None);

/// Sets the output directory of the build, `None` for the current
/// directory.
pub fn set_output_dir(dir: Option<&str>) {
    *OUTPUT_DIR.lock().unwrap_or_else(|e| e.into_inner()) = dir.map(str::to_owned);
}

/// The packages and classes the last build read (`microtype` for
/// `microtype.sty`), so that a hint does not suggest loading one that
/// is loaded.
static LOADED: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// Sets the packages and classes of the build from the files it read.
pub fn set_loaded<'a>(files: impl IntoIterator<Item = &'a Path>) {
    let files: Vec<&Path> = files.into_iter().collect();
    let names: Vec<String> = files
        .iter()
        .filter(|p| p.extension().is_some_and(|e| e == "sty" || e == "cls"))
        .filter_map(|p| p.file_stem().map(|s| s.to_string_lossy().into_owned()))
        .collect();
    let biblatex = names.iter().any(|n| n == "biblatex");
    *LOADED.lock().unwrap_or_else(|e| e.into_inner()) = names;
    let case = biblatex.then(|| biblatex_title_case(&files));
    *BIBLATEX_CASE.lock().unwrap_or_else(|e| e.into_inner()) = case;
}

/// Whether the biblatex styles a build read change the case of titles,
/// when it loaded biblatex.
static BIBLATEX_CASE: Mutex<Option<TitleCase>> = Mutex::new(None);

/// Whether the BibTeX style of the last BibTeX run changes the case of
/// titles.
static BST_CASE: Mutex<Option<TitleCase>> = Mutex::new(None);

/// Whether biblatex sets the titles in sentence case, for a build that
/// read `files`: some of its styles (`.bbx`, `.cbx`), its configuration
/// or the document's own files call `\MakeSentenceCase` (usually in
/// `\DeclareFieldFormat{titlecase}`). biblatex's own files only define
/// it.
fn biblatex_title_case(files: &[&Path]) -> TitleCase {
    let cwd = std::env::current_dir().unwrap_or_default();
    let sentence = files.iter().any(|p| {
        let name = p
            .file_name()
            .map(|n| n.to_string_lossy())
            .unwrap_or_default();
        if name.starts_with("blx-case") || name == "biblatex.sty" {
            return false;
        }
        let ext = p
            .extension()
            .map(|e| e.to_string_lossy())
            .unwrap_or_default();
        let style = matches!(ext.as_ref(), "bbx" | "cbx" | "dbx") || name == "biblatex.cfg";
        let own = p.is_relative() || p.starts_with(&cwd);
        (style || own)
            && std::fs::read(p)
                .is_ok_and(|b| retex_lsp::lint::calls_sentence_case(&String::from_utf8_lossy(&b)))
    });
    if sentence {
        TitleCase::Sentence
    } else {
        TitleCase::AsWritten
    }
}

/// Records whether the BibTeX style that BibTeX ran with changes the case
/// of titles.
pub fn set_bst_title_case(case: TitleCase) {
    *BST_CASE.lock().unwrap_or_else(|e| e.into_inner()) = Some(case);
}

/// Whether the bibliography style of the last build changes the case of
/// titles, if the build found out: from the biblatex styles it read, or
/// the BibTeX style.
pub fn title_case() -> Option<TitleCase> {
    let biblatex = *BIBLATEX_CASE.lock().unwrap_or_else(|e| e.into_inner());
    biblatex.or_else(|| *BST_CASE.lock().unwrap_or_else(|e| e.into_inner()))
}

/// Whether the build read package (or class) `name`.
fn loaded(name: &str) -> bool {
    LOADED
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .iter()
        .any(|n| n == name)
}

/// What the rules may look at.
pub struct Context {
    /// The directory of the document (where retex was started).
    pub root: PathBuf,
    /// The main document, relative to `root`.
    pub main: Option<String>,
    /// Source files read so far.
    sources: RefCell<HashMap<String, Option<String>>>,
}

impl Context {
    /// The context of a build started in the current directory.
    pub fn current() -> Context {
        Context::new(
            std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")),
            main_file_name(),
        )
    }

    pub fn new(root: PathBuf, main: Option<String>) -> Context {
        Context {
            root,
            main,
            sources: RefCell::new(HashMap::new()),
        }
    }

    /// The text of `file` (as the engine names it, e.g. `./main.tex`).
    fn source(&self, file: &str) -> Option<String> {
        self.sources
            .borrow_mut()
            .entry(file.to_owned())
            .or_insert_with(|| {
                let p = Path::new(file);
                let p = if p.is_absolute() {
                    p.to_path_buf()
                } else {
                    self.root.join(p)
                };
                let p = if p.exists() {
                    p
                } else {
                    p.with_extension("tex")
                };
                std::fs::read(p)
                    .ok()
                    .map(|b| String::from_utf8_lossy(&b).into_owned())
            })
            .clone()
    }

    /// The main document's name, as the engine would print it.
    fn main_file(&self) -> Option<String> {
        let m = self.main.as_ref()?;
        let m = if Path::new(m).extension().is_none() {
            format!("{m}.tex")
        } else {
            m.clone()
        };
        Some(if m.starts_with('/') || m.starts_with("./") {
            m
        } else {
            format!("./{m}")
        })
    }
}

/// What the earlier diagnostics left for the later ones.
#[derive(Default)]
struct State {
    /// The last error asked for a file name on the terminal.
    asked_file: bool,
    /// An unknown environment: its name, file and the line of its `\end`;
    /// the errors up to there are its consequences.
    unknown_env: Option<(String, String, u32)>,
    /// TeX started a formula for a math character or command found in
    /// text: the file and line; the "Missing $" that closes it follows.
    opened_math: Option<(Option<String>, u32)>,
    /// A "Missing number" at this place: the "Illegal unit" there follows.
    missing_number: Option<(Option<String>, Option<u32>, Option<usize>)>,
    /// A runaway argument: TeX's final "no legal \end" follows.
    runaway: bool,
    /// A paragraph ended inside an argument: the `}` meant to close it
    /// comes later, unmatched.
    runaway_par: bool,
    /// A display formula was not closed: TeX's "Display math should end
    /// with $$" follows.
    open_display: bool,
    /// Undefined references or citations were reported one by one.
    undefined_refs: bool,
    /// The errors shown so far.
    errors: usize,
    /// A package needs --shell-escape: what it then fails to do follows.
    no_shell_escape: bool,
    /// An image file could not be read here: graphicx's use of the image
    /// that was not saved follows.
    bad_image: Option<(Option<String>, Option<u32>)>,
}

/// The diagnostics to show for the engine's `diags` and the tools' `tools`
/// (biber, BibTeX, makeindex), these last.
pub fn with_tools(diags: &[Diagnostic], tools: &[Diagnostic], ctx: &Context) -> Vec<Diagnostic> {
    // When biber or BibTeX failed, the document's empty bibliography and
    // undefined citations follow from the error reported: not repeated.
    let bib_failed = tools.iter().any(|d| {
        d.severity == Severity::Error
            && matches!(d.origin.as_deref(), Some("biber" | "BibTeX" | "bibtex"))
    });
    let shown: Vec<Diagnostic> = if bib_failed {
        diags
            .iter()
            .filter(|d| !follows_bib_failure(d))
            .cloned()
            .collect()
    } else {
        diags.to_vec()
    };
    let mut all = explain(&shown, ctx);
    all.extend(tools.iter().cloned());
    all
}

/// Whether `d` is what a document says when its bibliography could not be
/// made: no bibliography, citations undefined, biber or BibTeX to be run.
fn follows_bib_failure(d: &Diagnostic) -> bool {
    let m = d.message.as_str();
    d.severity == Severity::Warning
        && (m.starts_with("Empty bibliography")
            || m.starts_with("There were undefined references")
            || m.starts_with("Please (re)run Biber")
            || m.starts_with("Please (re)run BibTeX")
            || m.starts_with("Please rerun BibTeX")
            || (m.starts_with("Citation ") && m.contains(" undefined")))
}

/// The diagnostics to show for `diags`.
pub fn explain(diags: &[Diagnostic], ctx: &Context) -> Vec<Diagnostic> {
    let mut out: Vec<Diagnostic> = Vec::with_capacity(diags.len());
    let mut st = State::default();
    // LaTeX reports `\verb` in an argument after the errors it caused.
    let verb_lines: Vec<(Option<String>, Option<u32>)> = diags
        .iter()
        .filter(|d| d.message.contains("\\verb illegal in"))
        .map(|d| (d.file.clone(), d.line))
        .collect();
    for d in diags {
        // What the document writes or shows: as it is.
        if d.severity == Severity::Note {
            out.push(d.clone());
            continue;
        }
        let mut d = d.clone();
        normalize(&mut d);
        if d.severity == Severity::Error
            && !d.message.contains("\\verb illegal in")
            && verb_lines.contains(&(d.file.clone(), d.line))
        {
            continue;
        }
        if follows_on(&d, &mut st) {
            continue;
        }
        st.asked_file = false;
        let layout = is_layout(&d.message);
        let rules: &[fn(&mut Diagnostic, &Context, &mut State) -> bool] = &[
            missing_file,
            unreadable_image,
            tagging,
            missing_svg,
            undefined_command,
            unknown_environment,
            missing_dollar,
            special_characters,
            unmatched_braces,
            runaway_argument,
            environments,
            lists_and_lines,
            preamble,
            unknown_option,
            unused_global_options,
            option_clash,
            scripts,
            numbers_and_units,
            endless_expansion,
            definitions,
            tables_and_floats,
            references,
            boxes,
            pages,
            fonts,
            font_shapes,
            shell_escape,
            pdf_strings,
        ];
        if !rules.iter().any(|r| r(&mut d, ctx, &mut st)) {
            split_long(&mut d);
            tex_help(&mut d);
        }
        if layout {
            d.facts.push(("layout".to_owned(), String::new()));
        }
        if d.severity == Severity::Error {
            st.errors += 1;
        }
        // Tokens removed from the same PDF string: one warning.
        if let Some(tok) = d.fact("pdfstring_token").map(str::to_owned)
            && let Some(prev) = out.iter_mut().find(|p| {
                p.fact("pdfstring_token").is_some() && p.file == d.file && p.line == d.line
            })
        {
            if let Some(note) = prev.notes.first_mut()
                && !note.contains(&format!("`{tok}`"))
            {
                note.push_str(&format!(", `{tok}`"));
            }
            continue;
        }
        // The same error again (a package retrying): counted once.
        if let Some(prev) = out
            .iter_mut()
            .filter(|_| d.fact("box").is_none())
            .find(|p| {
                p.severity == d.severity
                    && p.message == d.message
                    && p.file == d.file
                    && p.line == d.line
            })
        {
            let n = prev
                .notes
                .last()
                .and_then(|n| n.strip_prefix("reported "))
                .and_then(|n| n.split(' ').next())
                .and_then(|n| n.parse::<usize>().ok());
            match n {
                Some(n) => *prev.notes.last_mut().unwrap() = format!("reported {} times", n + 1),
                None => prev.notes.push("reported 2 times".to_owned()),
            }
            continue;
        }
        out.push(d);
    }
    merge_box_warnings(out)
}

/// Whether TeX's or LaTeX's `message` is about the layout only: lines
/// too wide or stretched, a float moved. The document's code is fine,
/// and there are often many.
fn is_layout(message: &str) -> bool {
    ["Overfull \\hbox", "Underfull \\hbox", "Underfull \\vbox"]
        .iter()
        .any(|p| message.starts_with(p))
        || message.contains("float specifier changed to")
}

/// TeX's "Font … not loadable" for the fonts fontspec tries while it looks
/// for a font: fontspec reports the font it could not find.
fn is_font_probe(d: &Diagnostic) -> bool {
    d.severity == Severity::Error
        && d.message.starts_with("Font ")
        && d.message.contains(" not loadable")
        && (d.message.contains("fontspec") || d.message.starts_with("Font TU/"))
}

/// The paragraph of a box warning: its file and line range.
fn paragraph_of(d: &Diagnostic) -> Option<(Option<String>, u32, u32)> {
    let range = d.fact("paragraph")?;
    let (a, b) = range.split_once('-')?;
    Some((d.file.clone(), a.parse().ok()?, b.parse().ok()?))
}

/// Joins the stretched lines of a paragraph into one warning, and drops
/// them when the paragraph has a line that is too wide (they make room
/// for it).
fn merge_box_warnings(diags: Vec<Diagnostic>) -> Vec<Diagnostic> {
    let overfull: Vec<_> = diags
        .iter()
        .filter(|d| d.fact("box") == Some("overfull"))
        .filter_map(paragraph_of)
        .collect();
    let mut out: Vec<Diagnostic> = Vec::with_capacity(diags.len());
    for d in diags {
        if d.fact("box") == Some("stretched")
            && let Some(par) = paragraph_of(&d)
        {
            if overfull.contains(&par) {
                continue;
            }
            if let Some(prev) = out.iter_mut().rev().find(|p| {
                p.fact("box") == Some("stretched") && paragraph_of(p).as_ref() == Some(&par)
            }) {
                if let Some(line) = d.notes.iter().find_map(|n| n.strip_prefix("the line: ")) {
                    let mut lines: Vec<String> = prev
                        .fact("lines")
                        .map(|l| l.split('\u{1}').map(str::to_owned).collect())
                        .unwrap_or_else(|| {
                            prev.notes
                                .iter()
                                .find_map(|n| n.strip_prefix("the line: "))
                                .map(str::to_owned)
                                .into_iter()
                                .collect()
                        });
                    lines.push(line.to_owned());
                    prev.facts.retain(|(k, _)| k != "lines");
                    prev.facts.push(("lines".to_owned(), lines.join("\u{1}")));
                    let n = lines.len();
                    prev.message = format!("the spaces of {n} lines here are stretched too far");
                    let shown = lines[..n.min(3)].join(", ");
                    let more = if n > 3 {
                        format!(" and {} more", n - 3)
                    } else {
                        String::new()
                    };
                    if let Some(note) = prev
                        .notes
                        .iter_mut()
                        .find(|x| x.starts_with("the line: ") || x.starts_with("the lines: "))
                    {
                        *note = format!("the lines: {shown}{more}");
                    }
                }
                continue;
            }
        }
        out.push(d);
    }
    out
}

/// The tails of LaTeX's error messages that refer to its interactive
/// help.
const TAILS: &[&str] = &[
    "Type H <return> for immediate help",
    "For immediate help type H <return>",
    "See the LaTeX manual or LaTeX Companion for explanation.",
];

/// Takes LaTeX's "LaTeX Error: " and "Package X Error: " prefixes into the
/// origin and drops the references to TeX's interactive help.
fn normalize(d: &mut Diagnostic) {
    if let Some(rest) = d.message.strip_prefix("LaTeX Error: ") {
        d.message = rest.to_owned();
        d.origin = Some("LaTeX".to_owned());
    } else {
        for kind in ["Package ", "Class "] {
            if let Some(rest) = d.message.strip_prefix(kind)
                && let Some((who, msg)) = rest.split_once(" Error: ")
                && !who.contains(' ')
            {
                d.origin = Some(format!("{kind}{who}"));
                d.message = msg.to_owned();
            }
        }
    }
    // Continuation lines of package messages start with `(name)` and
    // spaces to align them; the engine joined the lines.
    let mut m = d.message.trim().to_owned();
    if let Some(who) = d.origin.as_deref().and_then(|o| o.split(' ').nth(1)) {
        m = m.replace(&format!("({who})"), " ");
    }
    m = plain_text(&m);
    m = m.split_whitespace().collect::<Vec<_>>().join(" ");
    loop {
        let before = m.len();
        for t in TAILS {
            if let Some(s) = m.strip_suffix(t) {
                m = s.trim_end().to_owned();
            }
        }
        // "See the hyperref package documentation for explanation."
        if let Some(i) = m.rfind(" See the ")
            && m.ends_with("documentation for explanation.")
        {
            m.truncate(i);
        }
        if m.len() == before {
            break;
        }
    }
    // A message that ends with its own period, to which LaTeX's warning
    // adds one ("milestones..").
    if m.ends_with("..") && !m.ends_with("...") {
        m.pop();
    }
    if m.ends_with('.') && !m.ends_with("..") {
        m.pop();
    }
    d.message = m;
}

/// The text of a message whose markup LaTeX wrote out as it is
/// (`\texttt {\textbackslash milestone}` for `\milestone`, from a class
/// whose warning uses `\protect`): the arguments of the font commands
/// without the commands, and the characters of `\textbackslash` and its
/// kind.
fn plain_text(m: &str) -> String {
    const FONTS: &[&str] = &[
        "texttt",
        "textbf",
        "textit",
        "textsf",
        "textrm",
        "textsc",
        "textsl",
        "textup",
        "textmd",
        "emph",
        "textnormal",
    ];
    const CHARS: &[(&str, &str)] = &[
        ("textbackslash", "\\"),
        ("textbraceleft", "{"),
        ("textbraceright", "}"),
        ("textunderscore", "_"),
        ("textasciitilde", "~"),
        ("textasciicircum", "^"),
    ];
    let c: Vec<char> = m.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < c.len() {
        if c[i] == '\\' {
            let name: String = c[i + 1..]
                .iter()
                .take_while(|ch| ch.is_ascii_alphabetic())
                .collect();
            let mut j = i + 1 + name.len();
            // Also run into the next word, as LaTeX writes
            // `\protect\textbackslash milestone` (`\textbackslashmilestone`).
            if let Some((n, s)) = CHARS.iter().find(|(n, _)| name.starts_with(n)) {
                if name.len() == n.len() {
                    // The space after a control word is not text.
                    if c.get(j) == Some(&' ') {
                        j += 1;
                    }
                } else {
                    j = i + 1 + n.len();
                }
                out.push_str(s);
                i = j;
                continue;
            }
            if FONTS.contains(&name.as_str()) {
                while c.get(j) == Some(&' ') {
                    j += 1;
                }
                if c.get(j) == Some(&'{') {
                    // The argument is kept, the braces dropped: its
                    // closing brace is skipped where it is met.
                    let mut depth = 0;
                    let mut k = j;
                    while k < c.len() {
                        match c[k] {
                            '{' => depth += 1,
                            '}' => {
                                depth -= 1;
                                if depth == 0 {
                                    break;
                                }
                            }
                            _ => {}
                        }
                        k += 1;
                    }
                    if k < c.len() {
                        let inner: String = c[j + 1..k].iter().collect();
                        out.push_str(&plain_text(&inner));
                        i = k + 1;
                        continue;
                    }
                }
            }
        }
        out.push(c[i]);
        i += 1;
    }
    out
}

/// A long message no rule explains: its first clause is the headline, the
/// rest a note.
fn split_long(d: &mut Diagnostic) {
    let m = &d.message;
    if m.chars().count() > 90
        && let Some(i) = m.find("; ").or_else(|| m.find(". "))
        && i > 15
    {
        let mut rest = m[i + 2..].trim().to_owned();
        if let Some(c) = rest.get(..1) {
            rest = c.to_uppercase() + &rest[1..];
        }
        d.message.truncate(i);
        d.notes.insert(0, rest);
    }
}

/// Whether `d` only repeats an earlier failure.
fn follows_on(d: &Diagnostic, st: &mut State) -> bool {
    if d.message == "There were multiply-defined labels"
        || d.message.starts_with("Some font shapes were not available")
    {
        return true;
    }
    if d.severity == Severity::Warning && !d.message.starts_with("Empty `thebibliography'") {
        return st.undefined_refs
            && matches!(
                d.message.as_str(),
                "There were undefined references" | "There were undefined citations"
            )
            || d.message.starts_with("Label(s) may have changed");
    }
    if is_font_probe(d) {
        return true;
    }
    if st.no_shell_escape
        && (d.message.starts_with("You must have `")
            || file_not_found(&d.message)
                .is_some_and(|f| f.starts_with(".minted") || f.starts_with("_minted")))
    {
        return true;
    }
    if d.message == "Emergency stop" {
        // After TeX's "I can't find file", in a non-interactive mode.
        if st.asked_file
            && d.help
                .iter()
                .all(|h| h.contains("file error in nonstop mode"))
        {
            return true;
        }
        if (st.asked_file || st.errors > 0)
            && d.help
                .iter()
                .any(|h| h.contains("cannot \\read from terminal"))
        {
            // The fatal end of a question asked on the terminal after an
            // error (a missing file's name, whether to go on).
            return true;
        }
        if st.runaway && d.help.iter().any(|h| h.contains("no legal \\end found")) {
            return true;
        }
    }
    if let Some((env, file, end)) = &st.unknown_env {
        if let Some((_, closing)) = ended_by(&d.message)
            && closing == env
        {
            st.unknown_env = None;
            return true;
        }
        if d.file.as_ref() == Some(file) && d.line.is_some_and(|l| l <= *end) {
            return true;
        }
        st.unknown_env = None;
    }
    if d.message == "Missing $ inserted"
        && let Some((file, line)) = &st.opened_math
        && d.fact("math_line").and_then(|l| l.parse().ok()) == Some(*line)
        && &d.file == file
    {
        st.opened_math = None;
        return true;
    }
    if st.runaway_par && d.message == "Too many }'s" {
        st.runaway_par = false;
        return true;
    }
    if st.open_display && d.message.starts_with("Display math should end with $$") {
        st.open_display = false;
        return true;
    }
    if d.severity == Severity::Warning
        && st.undefined_refs
        && d.message.starts_with("Empty `thebibliography' environment")
    {
        return true;
    }
    if d.message.starts_with("Extra }, or forgotten $")
        && let Some((file, line)) = &st.opened_math
        && &d.file == file
        && d.line == Some(*line)
    {
        return true;
    }
    if d.message.starts_with("Illegal unit of measure")
        && st.missing_number == Some((d.file.clone(), d.line, d.column))
    {
        st.missing_number = None;
        return true;
    }
    if d.message.starts_with("Invalid image resource index")
        && st.bad_image == Some((d.file.clone(), d.line))
    {
        return true;
    }
    false
}

/// The `svg` package's `\includesvg` of a file that is not there.
fn missing_svg(d: &mut Diagnostic, ctx: &Context, _: &mut State) -> bool {
    if d.origin.as_deref() != Some("Package svg") {
        return false;
    }
    let Some(name) = d
        .message
        .strip_prefix("File `")
        .and_then(|r| r.strip_suffix("' is missing"))
        .map(str::to_owned)
    else {
        return false;
    };
    rewrite(d, format!("SVG image `{name}` not found"));
    let base = Path::new(&name)
        .file_stem()
        .map_or(name.clone(), |s| s.to_string_lossy().into_owned());
    let mut similar = Vec::new();
    walk(&ctx.root, 0, &mut |p| {
        if p.extension().is_some_and(|e| e.eq_ignore_ascii_case("svg"))
            && let Some(stem) = p.file_stem().map(|s| s.to_string_lossy().into_owned())
            && edit_distance(&stem, &base) <= 2
        {
            let rel = p.strip_prefix(&ctx.root).unwrap_or(p);
            similar.push(rel.display().to_string());
        }
    });
    similar.sort();
    similar.truncate(3);
    if similar.is_empty() {
        d.notes.push(
            "\\includesvg looks for the file next to the document and in the \\svgpath directories"
                .to_owned(),
        );
        d.help
            .push("check the file name and its directory (relative to the document)".to_owned());
    } else {
        d.help.push(format!("did you mean {}?", similar.join(", ")));
    }
    true
}

/// An image file that could not be read (`\saveimageresource`), such as
/// a damaged SVG file.
fn unreadable_image(d: &mut Diagnostic, _: &Context, st: &mut State) -> bool {
    let Some((name, why)) = d
        .message
        .strip_prefix("Image file `")
        .and_then(|r| r.split_once("': "))
    else {
        return false;
    };
    let (name, why) = (name.to_owned(), why.to_owned());
    rewrite(d, format!("cannot read image `{name}`"));
    let note = match why.strip_prefix("SVG: SVG data parsing failed cause ") {
        Some(xml) => {
            // roxmltree's position: `at LINE:COLUMN`.
            let xml = match xml.rsplit_once(" at ") {
                Some((what, pos)) => match pos.split_once(':') {
                    Some((l, c)) => format!("{what} at line {l}, column {c}"),
                    None => xml.to_owned(),
                },
                None => xml.to_owned(),
            };
            format!("the SVG file is not well-formed XML: {xml}")
        }
        None => why.strip_prefix("SVG: ").unwrap_or(&why).to_owned(),
    };
    d.notes.push(note);
    d.help.clear();
    d.help
        .push("the file may be damaged or incomplete: export it again".to_owned());
    st.bad_image = Some((d.file.clone(), d.line));
    true
}

/// LaTeX's tagging (`\DocumentMetadata{tagging=on}`, `--accessible`):
/// what its messages mean for the readers of the PDF.
fn tagging(d: &mut Diagnostic, _: &Context, _: &mut State) -> bool {
    let m = d.message.clone();
    if let Some(name) = m
        .strip_prefix("Alternative text for graphic is missing. Using '")
        .and_then(|r| r.split_once('\''))
        .map(|(n, _)| n.to_owned())
    {
        rewrite(d, format!("image `{name}` has no alternative text"));
        accessibility(d, "image-alt-text");
        d.notes
            .push("screen readers read its file name instead of a description".to_owned());
        let stem = name.rsplit_once('.').map_or(name.as_str(), |(s, _)| s);
        d.help.push(format!(
            "describe it: \\includegraphics[alt={{…}}]{{{stem}}}; a decorative image: \\includegraphics[artifact]{{{stem}}}"
        ));
        return true;
    }
    if m.starts_with("The package unicode-math is missing luamml will not create") {
        rewrite(d, "formulas are tagged without MathML");
        accessibility(d, "mathml");
        d.notes.push(
            "screen readers read MathML best; luamml makes it from unicode-math's formulas"
                .to_owned(),
        );
        d.help.push(
            "load unicode-math (it also changes the math fonts), or silence this with \\tagpdfsetup{math/mathml/luamml/load=false}"
                .to_owned(),
        );
        return true;
    }
    if let Some(lang) = m
        .strip_prefix("The language has not been set in \\DocumentMetadata. Setting it to '")
        .and_then(|r| r.split_once('\''))
        .map(|(l, _)| l.to_owned())
    {
        rewrite(d, format!("the PDF's language is taken to be `{lang}`"));
        accessibility(d, "language");
        d.severity = Severity::Note;
        d.help.push(
            "if that is wrong, set \\DocumentMetadata{lang=…} or babel's main language".to_owned(),
        );
        return true;
    }
    if let Some(class) = m
        .strip_prefix("The ")
        .and_then(|r| r.strip_suffix(" class is not compatible with \\DocumentMetadata"))
    {
        let class = class.to_owned();
        rewrite(
            d,
            format!("the {class} class does not support LaTeX's tagging yet"),
        );
        accessibility(d, "tagged");
        d.help.push(format!(
            "remove \\DocumentMetadata to build the {class} document untagged"
        ));
        return true;
    }
    // tagpdf's other messages: as they are, under the check of what the
    // tagging reports.
    if d.origin.as_deref() == Some("Package tagpdf") && d.severity != Severity::Note {
        crate::checks::mark(d, "tagging");
    }
    false
}

/// Marks `d` as a finding of the accessibility check `check`.
fn accessibility(d: &mut Diagnostic, check: &str) {
    d.origin = Some("accessibility".to_owned());
    crate::checks::mark(d, check);
}

/// For errors no rule explains: the help of a package's error, but not
/// TeX's own, written for its interactive dialog in its own voice ("I've
/// inserted something that you may have forgotten", "try typing `2'
/// now"): that stays in the log.
fn tex_help(d: &mut Diagnostic) {
    if d.severity != Severity::Error {
        return;
    }
    let joined = d.help.join(" ");
    let useless = joined.is_empty()
        || d.origin.is_none()
        || joined.contains("See the LaTeX manual or LaTeX Companion")
        || joined.contains("Try typing  <return>")
        || joined.contains("Type  I <command> <return>")
        || joined.contains("Your command was ignored")
        || dialog_voice(&joined);
    d.help = if useless { Vec::new() } else { vec![joined] };
}

/// Whether `help` speaks as TeX does in its dialog: in the first person,
/// or about what to type.
fn dialog_voice(help: &str) -> bool {
    let words: Vec<&str> = help
        .split(|c: char| !c.is_alphanumeric() && c != '\'')
        .filter(|w| !w.is_empty())
        .collect();
    words.iter().any(|w| {
        matches!(
            *w,
            "I" | "I've" | "I'll" | "I'm" | "I'd" | "me" | "my" | "typing" | "type" | "Type"
        )
    })
}

/// Clears what TeX said and sets the new headline.
fn rewrite(d: &mut Diagnostic, headline: impl Into<String>) {
    d.message = headline.into();
    d.origin = None;
    d.notes.clear();
    d.help.clear();
}

// ---------------------------------------------------------------------
// Source text

/// The 1-based line `n` of `text`.
fn line_of(text: &str, n: u32) -> Option<&str> {
    text.lines().nth((n as usize).checked_sub(1)?)
}

/// Points `d` at `file`, line `line` (1-based), marking the control
/// sequence or character that ends at character `end` of the line.
fn locate(d: &mut Diagnostic, ctx: &Context, file: &str, line: u32, end: usize) {
    let Some(text) = ctx.source(file) else { return };
    let Some(src) = line_of(&text, line) else {
        return;
    };
    d.file = Some(file.to_owned());
    d.line = Some(line);
    d.source = Some(src.to_owned());
    d.column = Some(end);
}

/// The character offset just after the first `needle` in `line` at or
/// after character `from`.
fn find_after(line: &str, needle: &str, from: usize) -> Option<usize> {
    let start = line.char_indices().nth(from).map_or(line.len(), |(i, _)| i);
    let i = line[start..].find(needle)? + start;
    Some(line[..i].chars().count() + needle.chars().count())
}

/// Where `key` ends in `line` as an argument of a command (`{key}`, or
/// in a list: `{a,key}`), else anywhere: a short key is often part of
/// another word.
fn find_key(line: &str, key: &str) -> Option<usize> {
    for (before, after) in [("{", "}"), ("{", ","), (",", "}"), (",", ","), (" ", "}")] {
        if let Some(end) = find_after(line, &format!("{before}{key}{after}"), 0) {
            return Some(end - after.chars().count());
        }
    }
    find_after(line, key, 0)
}

/// The first line (from `from`, 1-based) of `file` containing `needle`,
/// and the character offset after it.
fn find_line(text: &str, needle: &str, from: u32) -> Option<(u32, usize)> {
    text.lines()
        .enumerate()
        .skip((from as usize).saturating_sub(1))
        .find_map(|(i, l)| Some((i as u32 + 1, find_after(l, needle, 0)?)))
}

/// The control sequence ending at character `end` of the diagnostic's
/// source line (the one the error marker points at).
fn marked_cs(d: &Diagnostic) -> Option<String> {
    let chars: Vec<char> = d.source.as_ref()?.chars().collect();
    let end = d.column?.min(chars.len());
    let mut start = end;
    while start > 0 && chars[start - 1].is_alphabetic() {
        start -= 1;
    }
    (start > 0 && chars[start - 1] == '\\' && start < end)
        .then(|| chars[start - 1..end].iter().collect())
}

/// A position in a source file: 1-based line, 0-based character column.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Pos {
    line: u32,
    col: usize,
}

/// An opening brace without its closing one.
#[derive(Debug)]
struct Open {
    at: Pos,
    /// The command whose argument the brace starts, as `\name`.
    command: Option<String>,
}

/// Scans `text` up to `until` (or the end) and returns the braces still
/// open there, outermost first. Comments, escaped braces and `\verb`
/// are skipped.
fn open_braces(text: &str, until: Option<Pos>) -> Vec<Open> {
    let mut stack: Vec<Open> = Vec::new();
    // The characters of each line, for looking back at the command.
    let lines: Vec<Vec<char>> = text.lines().map(|l| l.chars().collect()).collect();
    let mut verbatim: Option<String> = None;
    for (n, chars) in lines.iter().enumerate() {
        let line = n as u32 + 1;
        if let Some(end) = &verbatim {
            if chars.iter().collect::<String>().contains(end.as_str()) {
                verbatim = None;
            }
            continue;
        }
        let mut i = 0;
        while i < chars.len() {
            let here = Pos { line, col: i };
            if until.is_some_and(|u| (here.line, here.col) >= (u.line, u.col)) {
                return stack;
            }
            match chars[i] {
                '%' => break,
                '\\' => {
                    let mut j = i + 1;
                    while j < chars.len() && chars[j].is_ascii_alphabetic() {
                        j += 1;
                    }
                    let name: String = chars[i + 1..j].iter().collect();
                    if name == "verb" && j < chars.len() {
                        let delim = chars[j];
                        let close = chars[j + 1..].iter().position(|&c| c == delim);
                        i = close.map_or(chars.len(), |k| j + 2 + k);
                        continue;
                    }
                    if name == "begin" {
                        let rest: String = chars[j..].iter().collect();
                        for env in ["verbatim", "lstlisting", "minted", "comment"] {
                            if rest.starts_with(&format!("{{{env}")) {
                                verbatim = Some(format!("\\end{{{env}"));
                            }
                        }
                        if verbatim.is_some() {
                            break;
                        }
                    }
                    i = if j == i + 1 { i + 2 } else { j };
                    continue;
                }
                '{' => stack.push(Open {
                    at: here,
                    command: command_before(&lines, n, i),
                }),
                '}' => {
                    stack.pop();
                }
                _ => {}
            }
            i += 1;
        }
    }
    stack
}

/// The command whose argument starts with the `{` at `lines[n][i]`: looks
/// back over earlier arguments (`{…}`, `[…]`) and spaces on the line.
fn command_before(lines: &[Vec<char>], n: usize, i: usize) -> Option<String> {
    let chars = &lines[n];
    let mut k = i;
    loop {
        while k > 0 && chars[k - 1] == ' ' {
            k -= 1;
        }
        if k == 0 {
            return None;
        }
        match chars[k - 1] {
            c @ ('}' | ']') => {
                let open = if c == '}' { '{' } else { '[' };
                let mut depth = 0;
                let mut j = k;
                loop {
                    if j == 0 {
                        return None;
                    }
                    j -= 1;
                    if chars[j] == c {
                        depth += 1;
                    } else if chars[j] == open {
                        depth -= 1;
                        if depth == 0 {
                            break;
                        }
                    }
                }
                k = j;
            }
            c if c.is_ascii_alphabetic() || c == '*' => {
                let end = k;
                if chars[k - 1] == '*' {
                    k -= 1;
                }
                while k > 0 && chars[k - 1].is_ascii_alphabetic() {
                    k -= 1;
                }
                return (k > 0 && chars[k - 1] == '\\').then(|| chars[k - 1..end].iter().collect());
            }
            _ => return None,
        }
    }
}

// ---------------------------------------------------------------------
// Files

/// The file name of LaTeX's "File `x' not found." message.
fn file_not_found(message: &str) -> Option<&str> {
    // TeX's own, for a file \input or the main file.
    if let Some(rest) = message.strip_prefix("I can't find file `") {
        return rest.strip_suffix("'.").or(rest.strip_suffix('\''));
    }
    let rest = message.strip_prefix("File `")?;
    let (name, tail) = rest.split_once('\'')?;
    tail.trim_start().starts_with("not found").then_some(name)
}

/// What a missing file is, for the message: (headline, note, the command
/// that loads it).
fn describe_file(name: &str) -> (String, Option<String>, Option<String>) {
    let (stem, ext) = name.rsplit_once('.').unwrap_or((name, ""));
    for (prefix, kind, command) in [
        ("beamercolortheme", "Beamer colour theme", "\\usecolortheme"),
        ("beamerfonttheme", "Beamer font theme", "\\usefonttheme"),
        ("beamerinnertheme", "Beamer inner theme", "\\useinnertheme"),
        ("beameroutertheme", "Beamer outer theme", "\\useoutertheme"),
        ("beamertheme", "Beamer theme", "\\usetheme"),
    ] {
        if ext == "sty"
            && let Some(theme) = stem.strip_prefix(prefix)
            && !theme.is_empty()
        {
            return (
                format!("{kind} `{theme}` not found"),
                Some(format!(
                    "{command}{{{theme}}} loads the file {name}, which retex cannot find"
                )),
                Some(command.to_owned()),
            );
        }
    }
    match ext {
        "sty" => (
            format!("package `{stem}` not found"),
            Some(format!(
                "\\usepackage{{{stem}}} loads the file {name}, which retex cannot find"
            )),
            Some("\\usepackage".to_owned()),
        ),
        "cls" => (
            format!("document class `{stem}` not found"),
            Some(format!(
                "\\documentclass{{{stem}}} loads the file {name}, which retex cannot find"
            )),
            Some("\\documentclass".to_owned()),
        ),
        _ => (format!("file `{name}` not found"), None, None),
    }
}

/// The image formats retex includes.
const IMAGE_EXTENSIONS: &[&str] = &[
    "pdf", "png", "jpg", "jpeg", "jbig2", "jb2", "svg", "jp2", "jpx", "gif", "webp", "tif", "tiff",
    "jxl",
];

/// Whether one of `programs` is on the search path (`PATH`).
fn on_path(programs: &[&str]) -> bool {
    let Some(path) = std::env::var_os("PATH") else {
        return false;
    };
    retex_kpath::split_paths(&path).into_iter().any(|dir| {
        programs.iter().any(|p| {
            dir.join(p).is_file() || (cfg!(windows) && dir.join(format!("{p}.exe")).is_file())
        })
    })
}

/// A missing `<figure>-eps-converted-to.pdf` (or `-ps-`): the PDF that
/// epstopdf makes from an EPS figure with `repstopdf`, which runs
/// Ghostscript. Says so, and whether Ghostscript is installed, instead
/// of looking for the file in TeX Live.
fn eps_conversion(d: &mut Diagnostic, ctx: &Context, name: &str) -> bool {
    let Some((stem, ext)) = [
        ("-eps-converted-to.pdf", "eps"),
        ("-ps-converted-to.pdf", "ps"),
    ]
    .iter()
    .find_map(|(suffix, ext)| name.strip_suffix(suffix).map(|s| (s, *ext))) else {
        return false;
    };
    let figure = format!("{stem}.{ext}");
    if !ctx.root.join(&figure).is_file() {
        return false;
    }
    rewrite(d, format!("the figure {figure} was not converted to PDF"));
    d.notes.push(format!(
        "epstopdf converts EPS figures with `repstopdf`, which runs Ghostscript; {name} is \
         the PDF it writes"
    ));
    if on_path(&["gs", "gswin64c", "gswin32c"]) {
        d.help.push(format!(
            "run `repstopdf {figure}` to see why the conversion failed (the shell escape must \
             allow it: restricted mode, the default, does)"
        ));
    } else {
        d.notes
            .push("Ghostscript (`gs`) is not installed, or not on the PATH".to_owned());
        d.help.push(
            "install Ghostscript (the package `ghostscript` of most systems), or convert the \
             figure to PDF and include the PDF"
                .to_owned(),
        );
    }
    true
}

/// Rewrites LaTeX's "File `x' not found" error.
fn missing_file(d: &mut Diagnostic, ctx: &Context, st: &mut State) -> bool {
    if d.severity != Severity::Error {
        return false;
    }
    let Some(name) = file_not_found(&d.message).map(str::to_owned) else {
        return false;
    };
    st.asked_file = true;
    if eps_conversion(d, ctx, &name) {
        return true;
    }
    let ext = Path::new(&name)
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase());
    let image_ext = ext
        .as_deref()
        .is_some_and(|e| IMAGE_EXTENSIONS.contains(&e) || matches!(e, "eps" | "ps"));
    let image = (ext.is_none() || image_ext) && marked_cs(d).is_none_or(|c| c != "\\input");
    if image
        && (image_ext
            || d.source
                .as_ref()
                .is_some_and(|s| s.contains("\\includegraphics")))
    {
        missing_image(d, ctx, &name);
        return true;
    }
    // A file of the document's own (an image, or a name with a
    // directory): it is not looked for in TeX Live.
    let own = image_ext || name.contains('/') || name.contains('\\');
    let (headline, note, command) = describe_file(&name);
    rewrite(d, headline);
    d.notes.extend(note);
    // LaTeX reports missing packages at the end of the preamble: point at
    // the command that loads it.
    if let (Some(cmd), Some(file)) = (command, d.file.clone())
        && let Some(text) = ctx.source(&file)
    {
        let arg = name.rsplit_once('.').map_or(name.as_str(), |(s, _)| s);
        let arg = [
            "beamercolortheme",
            "beamerfonttheme",
            "beamerinnertheme",
            "beameroutertheme",
            "beamertheme",
        ]
        .iter()
        .find_map(|p| arg.strip_prefix(p))
        .unwrap_or(arg);
        if let Some((line, _)) = text.lines().enumerate().find_map(|(i, l)| {
            (l.contains(&cmd) && l.contains(&format!("{arg}}}"))
                || l.contains(&cmd) && l.contains(&format!(",{arg}")))
            .then_some((i as u32 + 1, ()))
        }) && let Some(src) = line_of(&text, line)
            && let Some(end) = find_after(src, arg, 0)
        {
            locate(d, ctx, &file, line, end);
        }
    }
    // A search path without an empty entry replaces the default one: the
    // document's directory and the TeX installation are not searched.
    if let Some(path) = retex_kpath::job_var("TEXINPUTS")
        .or_else(|| std::env::var("TEXINPUTS").ok())
        .filter(|v| {
            !v.split(if cfg!(windows) { ';' } else { ':' })
                .any(str::is_empty)
        })
    {
        let sep = if cfg!(windows) { ';' } else { ':' };
        d.notes.push(format!(
            "TEXINPUTS={path} replaces the search path: without an empty entry, neither the \
             current directory nor the TeX installation is searched"
        ));
        d.help.push(format!(
            "end it with `{sep}` to search them as well: TEXINPUTS={path}{sep} retex …"
        ));
        return true;
    }
    let found = find_in_project(&ctx.root, &name);
    if let Some(path) = found.first() {
        let shown = shown_dir(ctx, path);
        d.notes.push(format!(
            "it exists in {shown}, but retex only looks next to the document and in the TeX \
             installation, not in subdirectories"
        ));
        let sep = if cfg!(windows) { ';' } else { ':' };
        d.help.push(format!(
            "add the directory to the search path with a line `ensure_path('TEXINPUTS', \
             '{shown}//');` in the project's latexmkrc, which latexmk reads too (`//` also \
             searches its subdirectories), or for one build: retex --texinputs={shown}//{sep} …"
        ));
        d.help.push(format!("or move {name} next to the document"));
    } else {
        let mut similar = similar_names(&ctx.root, &name);
        if similar.is_empty() && (name.ends_with(".sty") || name.ends_with(".cls")) {
            let command = if name.ends_with(".sty") {
                "\\usepackage"
            } else {
                "\\documentclass"
            };
            similar = similar_installed(&name)
                .iter()
                .filter_map(|n| n.rsplit_once('.'))
                .map(|(stem, _)| format!("{command}{{{stem}}}"))
                .collect();
        }
        if !similar.is_empty() {
            d.help
                .push(format!("did you mean {}?", similar.join(" or ")));
        }
        if own {
            d.notes.push(if Path::new(&name).is_absolute() {
                format!("there is no file {name}")
            } else {
                format!(
                    "retex looked for {name} {}",
                    join_places(&search_places(&[]))
                )
            });
            d.help
                .push("check the spelling and the path (relative to the document)".to_owned());
            return true;
        }
        match crate::texlive::missing_file(&name) {
            crate::texlive::Missing::Package { notes, help } => {
                d.notes.extend(notes);
                d.help.extend(help);
            }
            crate::texlive::Missing::NotInTexLive(note) => {
                d.notes.push(note);
                d.help
                    .push("check the spelling and the path (relative to the document)".to_owned());
            }
            crate::texlive::Missing::Unknown => {
                if let Some(note) = crate::texlive::pause_note() {
                    d.notes.push(note);
                }
                if name.ends_with(".sty") || name.ends_with(".cls") {
                    d.help.push(format!(
                        "check the spelling; if it belongs to a TeX Live package that is not \
                         installed, `tlmgr search --global --file {name}` names the package to \
                         install"
                    ));
                } else {
                    d.help.push(
                        "check the spelling and the path (relative to the document)".to_owned(),
                    );
                }
            }
        }
    }
    true
}

/// Where TeX looks for a file of the document's: the directory of the
/// document, the output directory (`-output-directory`), and the
/// directories of `\graphicspath` (`dirs`, for an image).
fn search_places(dirs: &[String]) -> Vec<String> {
    let mut places = vec!["next to the document".to_owned()];
    if let Some(out) = &*OUTPUT_DIR.lock().unwrap_or_else(|e| e.into_inner()) {
        places.push(format!("in the output directory {out}"));
    }
    match dirs {
        [] => {}
        [one] => places.push(format!("in the \\graphicspath directory {one}")),
        more => places.push(format!(
            "in the \\graphicspath directories {}",
            more.join(", ")
        )),
    }
    places
}

/// `a`, `a and b`, `a, b and c`.
fn join_places(places: &[String]) -> String {
    match places {
        [] => String::new(),
        [one] => one.clone(),
        [init @ .., last] => format!("{} and {last}", init.join(", ")),
    }
}

/// The directories of the document's `\graphicspath{{dir/}...}`: in the
/// file of the error, else in the main document (the last one given).
fn graphicspath(ctx: &Context, file: Option<&str>) -> Vec<String> {
    let mut files: Vec<String> = file.map(str::to_owned).into_iter().collect();
    files.extend(ctx.main.clone());
    for f in files {
        let Some(text) = ctx.source(&f) else {
            continue;
        };
        let mut dirs = None;
        for line in text.lines() {
            let code = code_of(line);
            let Some(i) = code.find("\\graphicspath") else {
                continue;
            };
            let rest = code[i + "\\graphicspath".len()..].trim_start();
            let Some(rest) = rest.strip_prefix('{') else {
                continue;
            };
            let mut found = Vec::new();
            let mut r = rest.trim_start();
            while let Some(after) = r.strip_prefix('{') {
                let Some((dir, more)) = after.split_once('}') else {
                    break;
                };
                found.push(dir.to_owned());
                r = more.trim_start();
            }
            dirs = Some(found);
        }
        if let Some(d) = dirs {
            return d;
        }
    }
    Vec::new()
}

/// `./dir` for the directory of `path`, relative to the project.
fn shown_dir(ctx: &Context, path: &Path) -> String {
    let dir = path.parent().unwrap_or(Path::new("."));
    let rel = dir.strip_prefix(&ctx.root).unwrap_or(dir);
    format!("./{}", rel.display())
        .trim_end_matches('/')
        .to_owned()
}

/// An `\includegraphics` of a file that is not there.
fn missing_image(d: &mut Diagnostic, ctx: &Context, name: &str) {
    rewrite(d, format!("image `{name}` not found"));
    let base = Path::new(name)
        .file_name()
        .map_or(name.to_owned(), |f| f.to_string_lossy().into_owned());
    // With an extension, the file of that name; without, the files of
    // that stem.
    let given_ext = Path::new(name).extension().is_some();
    let stem = if given_ext {
        Path::new(name)
            .file_stem()
            .map_or(base.clone(), |s| s.to_string_lossy().into_owned())
    } else {
        base.clone()
    };
    let mut usable = Vec::new();
    let mut other = Vec::new();
    walk(&ctx.root, 0, &mut |p| {
        let matches = if given_ext {
            p.file_name().is_some_and(|f| f.to_string_lossy() == base)
        } else {
            p.file_stem().is_some_and(|s| s.to_string_lossy() == base)
        };
        if matches {
            let ext = p
                .extension()
                .map(|e| e.to_string_lossy().to_lowercase())
                .unwrap_or_default();
            if IMAGE_EXTENSIONS.contains(&ext.as_str()) {
                usable.push(p.to_path_buf());
            } else {
                other.push(p.to_path_buf());
            }
        }
    });
    usable.sort_by_key(|p| p.components().count());
    if let Some(p) = usable.first() {
        let dir = shown_dir(ctx, p);
        let rel = p.strip_prefix(&ctx.root).unwrap_or(p);
        // With `/`, as TeX names files (also on Windows).
        let rel: Vec<_> = rel
            .components()
            .map(|c| c.as_os_str().to_string_lossy())
            .collect();
        d.notes.push(format!(
            "there is {}, in a directory retex does not search",
            rel.join("/")
        ));
        d.help.push(format!(
            "give the path: \\includegraphics{{{}/{base}}}",
            dir.trim_start_matches("./")
        ));
        d.help.push(format!(
            "or tell graphicx where images are, in the preamble: \\graphicspath{{{{{}/}}}}",
            dir.trim_start_matches("./")
        ));
        return;
    }
    if let Some(p) = other.first() {
        let rel = p.strip_prefix(&ctx.root).unwrap_or(p);
        d.notes.push(format!(
            "there is {}, but retex includes only PDF, PNG, JPEG, SVG, GIF, WebP, TIFF, JPEG 2000 \
             and JBIG2 images",
            rel.display()
        ));
        d.help.push("convert it to PDF, PNG or JPEG".to_owned());
        return;
    }
    let dirs = graphicspath(ctx, d.file.as_deref());
    let places = join_places(&search_places(&dirs));
    d.notes.push(if given_ext {
        format!("retex looked for {name} {places}")
    } else {
        format!(
            "retex looked for {name} with the extensions .pdf, .png, .jpg, .jpeg, .jbig2, .jb2, \
             .svg, .jp2, .jpx, .gif, .webp, .tif, .tiff and .jxl, {places}"
        )
    });
    // The same name with another extension where the image is looked
    // for: a source the image is made from (an SVG drawing for a PDF,
    // converted by a makefile), or the wrong extension.
    if given_ext {
        let rel = Path::new(name);
        let sibling = std::iter::once(String::new())
            .chain(dirs.iter().cloned())
            .find_map(|prefix| {
                let dir = ctx.root.join(&prefix).join(rel.parent()?);
                let mut found: Vec<String> = std::fs::read_dir(&dir)
                    .ok()?
                    .filter_map(Result::ok)
                    .map(|e| e.path())
                    .filter(|p| {
                        p.is_file()
                            && p.file_stem().is_some_and(|s| s.to_string_lossy() == stem)
                            && p.file_name().is_some_and(|f| f.to_string_lossy() != base)
                    })
                    .filter_map(|p| {
                        let shown = Path::new(&prefix).join(rel.parent()?).join(p.file_name()?);
                        let parts: Vec<_> = shown
                            .components()
                            .map(|c| c.as_os_str().to_string_lossy().into_owned())
                            .collect();
                        Some(parts.join("/"))
                    })
                    .collect();
                found.sort();
                found.into_iter().next()
            });
        if let Some(s) = sibling {
            d.notes.push(format!(
                "there is {s}, of the same name with another extension: if {name} is made \
                 from it, make it before the build"
            ));
            return;
        }
    }
    let similar: Vec<String> = {
        let mut v = Vec::new();
        walk(&ctx.root, 0, &mut |p| {
            let ext = p
                .extension()
                .map(|e| e.to_string_lossy().to_lowercase())
                .unwrap_or_default();
            if let Some(found) = p.file_stem().map(|s| s.to_string_lossy().into_owned())
                && IMAGE_EXTENSIONS.contains(&ext.as_str())
                && edit_distance(&found, &stem) <= 2
            {
                let rel = p.strip_prefix(&ctx.root).unwrap_or(p).with_extension("");
                v.push(rel.display().to_string());
            }
        });
        v.sort();
        v.dedup();
        v.truncate(3);
        v
    };
    if !similar.is_empty() {
        d.help.push(format!(
            "did you mean {}?",
            similar
                .iter()
                .map(|s| format!("\\includegraphics{{{s}}}"))
                .collect::<Vec<_>>()
                .join(" or ")
        ));
    } else {
        d.help
            .push("check the file name and its directory (relative to the document)".to_owned());
    }
}

/// Directories not searched for project files.
fn skipped_dir(name: &str) -> bool {
    name.starts_with('.') || matches!(name, "node_modules" | "target" | "build" | "_minted")
}

/// Files named `name` under `root` (at most a few levels deep), nearest
/// first.
fn find_in_project(root: &Path, name: &str) -> Vec<PathBuf> {
    let mut found = Vec::new();
    walk(root, 0, &mut |p| {
        if p.file_name().is_some_and(|f| f == name) {
            found.push(p.to_path_buf());
        }
    });
    found.sort_by_key(|p| p.components().count());
    found
}

/// Project files whose names are close to `name` (a typo).
fn similar_names(root: &Path, name: &str) -> Vec<String> {
    let mut out = Vec::new();
    walk(root, 0, &mut |p| {
        if let Some(f) = p.file_name().and_then(|f| f.to_str())
            && f != name
            && edit_distance(f, name) <= 2
            && !out.contains(&f.to_owned())
        {
            out.push(f.to_owned());
        }
    });
    out.truncate(3);
    out
}

/// Installed packages or classes (by the extension of `name`) whose names
/// differ from `name` by one edit, or two for longer names; the closest
/// first, at most three.
fn similar_installed(name: &str) -> Vec<String> {
    let Some((stem, ext)) = name.rsplit_once('.') else {
        return Vec::new();
    };
    let Some(k) = crate::texlive::kpathsea() else {
        return Vec::new();
    };
    let max = if stem.chars().count() >= 6 { 2 } else { 1 };
    let mut found: Vec<(usize, String)> = k
        .installed_names(&format!(".{ext}"))
        .into_iter()
        .filter(|n| n != name)
        .map(|n| (edit_distance(&n, name), n))
        .filter(|(d, _)| *d <= max)
        .collect();
    found.sort();
    found.into_iter().take(3).map(|(_, n)| n).collect()
}

/// Calls `f` on the files under `dir`, down to depth 4. A symbolic link to
/// a directory is walked as one (the depth limit ends a cycle of links).
fn walk(dir: &Path, depth: usize, f: &mut impl FnMut(&Path)) {
    if depth > 4 {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<_> = entries.flatten().collect();
    entries.sort_by_key(|e| e.file_name());
    for e in entries {
        let p = e.path();
        let Ok(t) = e.file_type() else { continue };
        if t.is_dir() || (t.is_symlink() && p.is_dir()) {
            if !e.file_name().to_str().is_some_and(skipped_dir) {
                walk(&p, depth + 1, f);
            }
        } else {
            f(&p);
        }
    }
}

/// The Levenshtein distance between two strings.
pub fn edit_distance(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    for i in 1..=a.len() {
        let mut cur = vec![i; b.len() + 1];
        for j in 1..=b.len() {
            let cost = usize::from(a[i - 1] != b[j - 1]);
            cur[j] = (prev[j] + 1).min(cur[j - 1] + 1).min(prev[j - 1] + cost);
        }
        prev = cur;
    }
    prev[b.len()]
}

// ---------------------------------------------------------------------
// Commands and environments

/// Commands of common packages: (command, package).
const PACKAGE_COMMANDS: &[(&str, &str)] = &[
    ("includegraphics", "graphicx"),
    ("graphicspath", "graphicx"),
    ("rotatebox", "graphicx"),
    ("scalebox", "graphicx"),
    ("resizebox", "graphicx"),
    ("url", "url"),
    ("href", "hyperref"),
    ("hypersetup", "hyperref"),
    ("autoref", "hyperref"),
    ("nameref", "hyperref"),
    ("textcolor", "xcolor"),
    ("color", "xcolor"),
    ("colorbox", "xcolor"),
    ("definecolor", "xcolor"),
    ("rowcolor", "xcolor (with the table option)"),
    ("toprule", "booktabs"),
    ("midrule", "booktabs"),
    ("bottomrule", "booktabs"),
    ("cmidrule", "booktabs"),
    ("multirow", "multirow"),
    ("mathbb", "amssymb"),
    ("mathfrak", "amssymb"),
    ("checkmark", "amssymb"),
    ("mathscr", "mathrsfs"),
    ("text", "amsmath"),
    ("eqref", "amsmath"),
    ("DeclareMathOperator", "amsmath"),
    ("operatorname", "amsmath"),
    ("boldsymbol", "amsmath"),
    ("dfrac", "amsmath"),
    ("tfrac", "amsmath"),
    ("binom", "amsmath"),
    ("xrightarrow", "amsmath"),
    ("intertext", "amsmath"),
    ("numberwithin", "amsmath"),
    ("coloneqq", "mathtools"),
    ("bm", "bm"),
    ("cref", "cleveref"),
    ("Cref", "cleveref"),
    ("SI", "siunitx"),
    ("si", "siunitx"),
    ("qty", "siunitx"),
    ("unit", "siunitx"),
    ("num", "siunitx"),
    ("lipsum", "lipsum"),
    ("blindtext", "blindtext"),
    ("enquote", "csquotes"),
    ("xspace", "xspace"),
    ("todo", "todonotes"),
    ("missingfigure", "todonotes"),
    ("citep", "natbib"),
    ("citet", "natbib"),
    ("citeauthor", "natbib"),
    ("addbibresource", "biblatex"),
    ("printbibliography", "biblatex"),
    ("parencite", "biblatex"),
    ("textcite", "biblatex"),
    ("autocite", "biblatex"),
    ("tikz", "tikz"),
    ("usetikzlibrary", "tikz"),
    ("lstinline", "listings"),
    ("lstset", "listings"),
    ("mintinline", "minted"),
    ("geometry", "geometry"),
    ("newgeometry", "geometry"),
    ("setmainfont", "fontspec"),
    ("setsansfont", "fontspec"),
    ("setmonofont", "fontspec"),
    ("captionof", "caption"),
    ("captionsetup", "caption"),
    ("subcaption", "subcaption"),
    ("FloatBarrier", "placeins"),
    ("ding", "pifont"),
    ("cancel", "cancel"),
    ("ce", "mhchem"),
    ("sout", "ulem"),
    ("uline", "ulem"),
    ("hl", "soul"),
    ("thead", "makecell"),
    ("makecell", "makecell"),
    ("setstretch", "setspace"),
    ("onehalfspacing", "setspace"),
    ("doublespacing", "setspace"),
    ("pagestyle{fancy}", "fancyhdr"),
    ("fancyhead", "fancyhdr"),
    ("fancyfoot", "fancyhdr"),
    ("titleformat", "titlesec"),
    ("setlist", "enumitem"),
    ("newtheoremstyle", "amsthm"),
    ("theoremstyle", "amsthm"),
    ("qedhere", "amsthm"),
    ("arraybackslash", "array"),
    ("ifthenelse", "ifthen"),
    ("euro", "eurosym"),
    ("textcelsius", "textcomp"),
    ("pgfmathsetmacro", "pgf (or tikz)"),
    ("algorithmic", "algorithmic"),
    ("State", "algpseudocode"),
    ("Require", "algpseudocode"),
];

/// Environments of common packages: (environment, package).
const PACKAGE_ENVIRONMENTS: &[(&str, &str)] = &[
    ("align", "amsmath"),
    ("align*", "amsmath"),
    ("alignat", "amsmath"),
    ("alignat*", "amsmath"),
    ("gather", "amsmath"),
    ("gather*", "amsmath"),
    ("multline", "amsmath"),
    ("multline*", "amsmath"),
    ("flalign", "amsmath"),
    ("equation*", "amsmath"),
    ("split", "amsmath"),
    ("cases", "amsmath"),
    ("matrix", "amsmath"),
    ("pmatrix", "amsmath"),
    ("bmatrix", "amsmath"),
    ("vmatrix", "amsmath"),
    ("Bmatrix", "amsmath"),
    ("subequations", "amsmath"),
    ("proof", "amsthm"),
    ("tikzpicture", "tikz"),
    ("axis", "pgfplots"),
    ("lstlisting", "listings"),
    ("minted", "minted"),
    ("tabularx", "tabularx"),
    ("tabulary", "tabulary"),
    ("longtable", "longtable"),
    ("subfigure", "subcaption"),
    ("subtable", "subcaption"),
    ("algorithm", "algorithm"),
    ("algorithmic", "algpseudocode"),
    ("multicols", "multicol"),
    ("wrapfigure", "wrapfig"),
    ("comment", "comment"),
    ("landscape", "pdflscape"),
    ("spacing", "setspace"),
    ("onehalfspace", "setspace"),
    ("adjustwidth", "changepage"),
    ("mdframed", "mdframed"),
    ("tcolorbox", "tcolorbox"),
    ("Verbatim", "fancyvrb"),
    ("appendices", "appendix"),
    ("threeparttable", "threeparttable"),
    ("figure*", "a two-column layout"),
    ("frame", "the beamer class"),
    ("columns", "the beamer class"),
];

/// Theorem-like environments, defined with `\newtheorem`.
const THEOREMS: &[&str] = &[
    "theorem",
    "lemma",
    "corollary",
    "proposition",
    "definition",
    "remark",
    "example",
    "conjecture",
    "claim",
    "assumption",
    "exercise",
    "problem",
    "notation",
    "observation",
];

/// Environments of LaTeX and the standard classes, for "did you mean".
const STANDARD_ENVIRONMENTS: &[&str] = &[
    "itemize",
    "enumerate",
    "description",
    "figure",
    "table",
    "tabular",
    "tabular*",
    "equation",
    "eqnarray",
    "center",
    "flushleft",
    "flushright",
    "quote",
    "quotation",
    "verse",
    "verbatim",
    "minipage",
    "array",
    "abstract",
    "thebibliography",
    "titlepage",
    "displaymath",
    "math",
    "picture",
    "list",
    "trivlist",
    "filecontents",
    "document",
    "theindex",
    "tabbing",
    "letter",
];

/// The package that defines `\name`, if it is a common one.
fn package_of(name: &str) -> Option<&'static str> {
    PACKAGE_COMMANDS
        .iter()
        .find(|(c, _)| *c == name)
        .map(|(_, p)| *p)
}

/// Rewrites "Undefined control sequence".
fn undefined_command(d: &mut Diagnostic, ctx: &Context, _: &mut State) -> bool {
    let Some(rest) = d.message.strip_prefix("Undefined control sequence") else {
        return false;
    };
    let name = rest.trim().to_owned();
    let name = if name.is_empty() {
        marked_cs(d).unwrap_or_default()
    } else {
        name
    };
    let in_document = d.file.as_deref().is_some_and(|f| is_document_file(ctx, f));
    let similar: Vec<String> = d
        .fact("similar")
        .map(|s| s.split(' ').map(str::to_owned).collect())
        .unwrap_or_default();
    if name.is_empty() {
        rewrite(d, "undefined command");
        return true;
    }
    if !in_document {
        // Inside a package or class: the macro it uses is missing, most
        // likely a package version or loading-order problem.
        let file = d.file.clone().unwrap_or_default();
        rewrite(d, format!("undefined command {name} (in {file})"));
        d.notes.push(format!(
            "{file} uses {name}, which is not defined at this point"
        ));
        d.help.push(
            "this usually means two packages do not fit together, or one is loaded too \
             early or too late: try changing the order of the \\usepackage lines"
                .to_owned(),
        );
        return true;
    }
    let bare = name.trim_start_matches('\\');
    rewrite(d, format!("undefined command {name}"));
    // A primitive of pdfTeX: the document is written for pdflatex.
    if let Some(counterpart) = retex_engine::primitives::pdftex_only(bare) {
        d.notes.push(format!(
            "{name} is a primitive of pdfTeX (pdflatex); retex follows LuaTeX, which does not have it"
        ));
        match counterpart {
            Some(x) => d.help.push(format!(
                "LuaTeX's counterpart is {x}; \\usepackage{{luatex85}} defines {name} and the \
                 other pdfTeX names this way"
            )),
            None => d.help.push(
                "LuaTeX has no counterpart; the document needs pdflatex, or code that does \
                 not use this primitive"
                    .to_owned(),
            ),
        }
        return true;
    }
    if let Some(pkg) = package_of(bare) {
        d.notes.push(format!(
            "{name} is defined by the {pkg} package, which is not loaded"
        ));
        if let Some(p) = pkg
            .split(' ')
            .next()
            .filter(|p| !p.is_empty() && *p != "a" && *p != "the")
        {
            d.help
                .push(format!("add \\usepackage{{{p}}} to the preamble"));
            d.fixes.extend(add_package_fix(ctx, p));
        }
        return true;
    }
    // A known command glued to a word before names merely close to it.
    if let Some((help, fix)) = glued_command(bare) {
        d.help.push(help);
        set_fixes(d, &name, vec![fix]);
        return true;
    }
    if !similar.is_empty() {
        d.help
            .push(format!("did you mean {}?", similar.join(" or ")));
        set_fixes(d, &name, similar);
        return true;
    }
    d.help.push(
        "check the spelling; if it comes from a package, load the package with \\usepackage; \
         to define it yourself, use \\newcommand"
            .to_owned(),
    );
    true
}

/// The fix adding `\usepackage{pkg}` to the preamble of the main file,
/// after its last `\usepackage` (before hyperref) or its
/// `\documentclass`, unless the build or the preamble loads it.
fn add_package_fix(ctx: &Context, pkg: &str) -> Option<Fix> {
    if loaded(pkg) {
        return None;
    }
    let main = ctx.main_file()?;
    let text = ctx.source(&main)?;
    let line = retex_lsp::lint::package_insertion(&text, pkg)?;
    let source = text.lines().nth(line as usize - 1)?;
    let end = source.chars().count();
    Some(
        Fix::new(end, end, format!("\n\\usepackage{{{pkg}}}"))
            .titled(format!("Add \\usepackage{{{pkg}}}"))
            .at(main, line, source),
    )
}

/// The fixes of `d` that replace the command `name`, where its source
/// line shows it, by each of `replacements`.
fn set_fixes(d: &mut Diagnostic, name: &str, replacements: Vec<String>) {
    if marked_cs(d).as_deref() != Some(name) {
        return;
    }
    let len = d.source.as_deref().map_or(0, |s| s.chars().count());
    let end = d.column.unwrap_or(0).min(len);
    let start = end - name.chars().count();
    d.fixes = replacements
        .into_iter()
        .map(|replacement| {
            let title = format!("Use {replacement}");
            Fix::new(start, end, replacement).titled(title)
        })
        .collect();
}

/// A known command followed by letters (`\LaTeXis`): the space or braces
/// that should separate them, and the name fixed.
fn glued_command(name: &str) -> Option<(String, String)> {
    for known in [
        "LaTeX",
        "TeX",
        "today",
        "ldots",
        "dots",
        "alpha",
        "beta",
        "item",
        "noindent",
        "centering",
        "par",
        "newline",
        "bigskip",
        "medskip",
        "smallskip",
        "hline",
        "hfill",
        "vfill",
        "large",
        "Large",
        "small",
        "footnotesize",
        "tiny",
        "huge",
        "Huge",
        "bfseries",
        "itshape",
        "ttfamily",
    ] {
        if let Some(tail) = name.strip_prefix(known)
            && !tail.is_empty()
            && tail.chars().all(|c| c.is_ascii_alphabetic())
        {
            return Some((
                format!(
                    "a command name ends at the first non-letter: write \\{known}{{}}{tail} or \\{known} {tail}"
                ),
                format!("\\{known}{{}}{tail}"),
            ));
        }
    }
    None
}

/// Whether `file` is part of the document (not an installed package).
fn is_document_file(ctx: &Context, file: &str) -> bool {
    let p = Path::new(file);
    let p = if p.is_absolute() {
        p.to_path_buf()
    } else {
        ctx.root.join(p)
    };
    p.starts_with(&ctx.root) && p.extension().is_some_and(|e| e == "tex" || e == "ltx")
        || p.extension().is_none()
}

/// The environment of "Environment x undefined".
fn unknown_environment(d: &mut Diagnostic, ctx: &Context, st: &mut State) -> bool {
    let Some(env) = d
        .message
        .strip_prefix("Environment ")
        .and_then(|r| r.strip_suffix(" undefined"))
        .map(str::to_owned)
    else {
        return false;
    };
    rewrite(d, format!("unknown environment `{env}`"));
    if let Some((_, pkg)) = PACKAGE_ENVIRONMENTS.iter().find(|(e, _)| *e == env) {
        if pkg.starts_with("a ") || pkg.starts_with("the ") {
            d.notes.push(format!("the {env} environment needs {pkg}"));
        } else {
            d.notes.push(format!(
                "the {env} environment is defined by the {pkg} package, which is not loaded"
            ));
            d.help
                .push(format!("add \\usepackage{{{pkg}}} to the preamble"));
            d.fixes.extend(add_package_fix(ctx, pkg));
        }
    } else if THEOREMS.contains(&env.as_str()) {
        let mut title = env.clone();
        title[..1].make_ascii_uppercase();
        d.notes.push(format!(
            "theorem-like environments such as {env} are declared by the document"
        ));
        d.help.push(format!(
            "declare it in the preamble: \\newtheorem{{{env}}}{{{title}}}"
        ));
    } else {
        let mut close: Vec<&str> = STANDARD_ENVIRONMENTS
            .iter()
            .chain(PACKAGE_ENVIRONMENTS.iter().map(|(e, _)| e))
            .copied()
            .filter(|e| edit_distance(e, &env) <= 2)
            .collect();
        close.dedup();
        close.truncate(3);
        if !close.is_empty() {
            d.help.push(format!(
                "did you mean {}?",
                close
                    .iter()
                    .map(|e| format!("`{e}`"))
                    .collect::<Vec<_>>()
                    .join(" or ")
            ));
        } else {
            d.help.push(
                "check the name; if it comes from a package, load the package with \
                 \\usepackage; to define it yourself, use \\newenvironment"
                    .to_owned(),
            );
        }
    }
    if let (Some(file), Some(line)) = (d.file.clone(), d.line)
        && let Some(text) = ctx.source(&file)
        && let Some((end, _)) = find_line(&text, &format!("\\end{{{env}}}"), line)
    {
        d.notes.push(format!(
            "the errors up to its \\end{{{env}}} (line {end}) are not shown"
        ));
        st.unknown_env = Some((env, file, end));
    }
    true
}

/// (opened, closing) of "\begin{x} on input line n ended by \end{y}" or
/// "\begin{x} ended by \end{y}".
fn ended_by(message: &str) -> Option<(&str, &str)> {
    let rest = message.strip_prefix("\\begin{")?;
    let (open, rest) = rest.split_once('}')?;
    let (_, closing) = rest.split_once("ended by \\end{")?;
    Some((open, closing.strip_suffix('}')?))
}

/// \begin…\end mismatches.
fn environments(d: &mut Diagnostic, ctx: &Context, _: &mut State) -> bool {
    let Some((open, closing)) = ended_by(&d.message).map(|(a, b)| (a.to_owned(), b.to_owned()))
    else {
        return false;
    };
    let begin_line: Option<u32> = d
        .message
        .split_once(" on input line ")
        .and_then(|(_, r)| r.split(' ').next())
        .and_then(|n| n.parse().ok());
    let end_line = d.line;
    if open == "document" {
        rewrite(
            d,
            format!("\\end{{{closing}}} without \\begin{{{closing}}}"),
        );
        d.notes
            .push(format!("no {closing} environment is open here"));
        d.help.push(format!(
            "remove it, or add \\begin{{{closing}}} where the environment starts"
        ));
        return true;
    }
    if closing == "document" {
        rewrite(d, format!("\\begin{{{open}}} is never closed"));
        if let (Some(file), Some(line)) = (d.file.clone(), begin_line)
            && let Some(text) = ctx.source(&file)
            && let Some(src) = line_of(&text, line)
            && let Some(end) = find_after(src, &format!("\\begin{{{open}}}"), 0)
        {
            locate(d, ctx, &file, line, end);
        }
        if let Some(e) = end_line {
            d.notes
                .push(format!("it is still open at \\end{{document}} on line {e}"));
        }
        d.help.push(format!(
            "add \\end{{{open}}} where the {open} environment ends"
        ));
        return true;
    }
    rewrite(
        d,
        format!("\\begin{{{open}}} is ended by \\end{{{closing}}}"),
    );
    if let Some(l) = begin_line {
        d.notes.push(format!(
            "the environment open here is {open}, begun on line {l}"
        ));
    }
    d.help.push(format!(
        "write \\end{{{open}}}, or look for a missing \\end{{…}} or \\begin{{{closing}}} in between"
    ));
    true
}

// ---------------------------------------------------------------------
// Math and special characters

/// Commands that only work in math mode, as found in text.
fn is_math_command(tok: &str) -> bool {
    tok.starts_with('\\') && tok.len() > 2
}

/// Rewrites "Missing $ inserted".
fn missing_dollar(d: &mut Diagnostic, ctx: &Context, st: &mut State) -> bool {
    if d.message != "Missing $ inserted" {
        return false;
    }
    let tok = d.fact("token").unwrap_or("").to_owned();
    let math_line: Option<u32> = d.fact("math_line").and_then(|l| l.parse().ok());
    if let Some(start) = math_line {
        // In a formula, at something that cannot be in one: most often
        // the end of the paragraph, because the closing `$` is missing.
        let file = d.file.clone();
        rewrite(d, "formula not closed");
        let mut closing = "`$` (or `\\)`)";
        if let Some(f) = &file
            && let Some(text) = ctx.source(f)
            && let Some(src) = line_of(&text, start)
        {
            let opener = ["\\[", "$$", "\\(", "$"]
                .iter()
                .filter_map(|o| src.rfind(o).map(|i| (i, *o)))
                .max_by_key(|(i, o)| (*i, o.len()));
            if let Some((i, o)) = opener {
                closing = match o {
                    "\\[" => "`\\]`",
                    "$$" => "`$$` (better: write the formula as \\[ … \\])",
                    "\\(" => "`\\)`",
                    _ => closing,
                };
                st.open_display = o == "\\[" || o == "$$";
                locate(
                    d,
                    ctx,
                    f,
                    start,
                    src[..i].chars().count() + o.chars().count(),
                );
            }
        }
        match tok.as_str() {
            "\\par" | "\\end" | "" => {
                d.notes.push(format!(
                    "the formula begun on line {start} is still open at the end of the \
                     paragraph; formulas cannot contain blank lines"
                ));
                d.help
                    .push(format!("add the closing {closing} where the formula ends"));
            }
            t => {
                d.notes.push(format!("{t} cannot be used in a formula"));
                d.help.push(format!(
                    "close the formula before {t}, or check for a missing {closing}"
                ));
            }
        }
        return true;
    }
    st.opened_math = Some((d.file.clone(), d.line.unwrap_or(0)));
    match tok.as_str() {
        "_" | "^" => {
            let what = if tok == "_" {
                "subscript"
            } else {
                "superscript"
            };
            rewrite(d, format!("`{tok}` outside a formula"));
            d.notes.push(format!(
                "in text, `{tok}` is a special character: it makes a {what}, which only exists in math mode"
            ));
            if tok == "_" {
                d.help.push("write \\_ for an underscore in text (\\texttt{my\\_file.txt}, or \\path{…} from the url package for file names)".to_owned());
            } else {
                d.help
                    .push("write \\textasciicircum{} for a caret in text".to_owned());
            }
            d.help
                .push(format!("for a {what}, put it in a formula: $x{tok}{{1}}$"));
        }
        t if is_math_command(t) => {
            // The token may come from the expansion of the command the
            // source shows (\frac gives \over): name the latter.
            let shown = d
                .source
                .as_deref()
                .zip(d.column)
                .and_then(|(s, c)| last_command(s, c));
            let t = match shown {
                Some(cmd) if !d.source.as_deref().is_some_and(|s| s.contains(t)) => cmd,
                _ => t.to_owned(),
            };
            let t = t.as_str();
            rewrite(d, format!("{t} can only be used in math mode"));
            let call = d
                .source
                .as_deref()
                .zip(d.column)
                .and_then(|(s, c)| command_call(s, t, c));
            d.help.push(format!(
                "put it in a formula: ${}$ (or \\({}\\))",
                call.as_deref().unwrap_or(t),
                call.as_deref().unwrap_or(t)
            ));
        }
        _ => return false,
    }
    true
}

/// The last control word before character `col` of `line`.
fn last_command(line: &str, col: usize) -> Option<String> {
    let chars: Vec<char> = line.chars().take(col).collect();
    let i = chars.iter().rposition(|&c| c == '\\')?;
    let name: String = chars[i + 1..]
        .iter()
        .take_while(|c| c.is_ascii_alphabetic())
        .collect();
    (!name.is_empty()).then(|| format!("\\{name}"))
}

/// The text of the call of `cmd` (with its braced arguments) that ends
/// around character `col` of `line`.
fn command_call(line: &str, cmd: &str, col: usize) -> Option<String> {
    let chars: Vec<char> = line.chars().collect();
    let name: Vec<char> = cmd.chars().collect();
    let mut start = None;
    for i in (0..=col.min(chars.len()).saturating_sub(name.len().min(col))).rev() {
        if chars[i..].starts_with(&name) {
            start = Some(i);
            break;
        }
    }
    let start = start?;
    let mut i = start + name.len();
    while i < chars.len() && chars[i] == '{' {
        let mut depth = 0;
        while i < chars.len() {
            match chars[i] {
                '{' => depth += 1,
                '}' => {
                    depth -= 1;
                    if depth == 0 {
                        i += 1;
                        break;
                    }
                }
                _ => {}
            }
            i += 1;
        }
    }
    Some(chars[start..i].iter().collect())
}

/// Unescaped `&` and `#`.
fn special_characters(d: &mut Diagnostic, _: &Context, _: &mut State) -> bool {
    if d.message == "Misplaced alignment tab character &" {
        rewrite(d, "unescaped `&`");
        d.notes.push(
            "`&` separates the columns of tabular, array, align and other alignments; \
             elsewhere it is an error"
                .to_owned(),
        );
        d.help.push("write \\& for an ampersand".to_owned());
        return true;
    }
    if d.message
        .starts_with("You can't use `macro parameter character #'")
    {
        rewrite(d, "unescaped `#`");
        d.notes
            .push("`#` stands for the arguments (#1, #2, …) in definitions of commands".to_owned());
        d.help.push("write \\# for a hash sign".to_owned());
        return true;
    }
    false
}

/// `x_1_2`, `x^2^3`.
fn scripts(d: &mut Diagnostic, _: &Context, _: &mut State) -> bool {
    let (what, c) = match d.message.as_str() {
        "Double subscript" => ("subscript", '_'),
        "Double superscript" => ("superscript", '^'),
        _ => return false,
    };
    rewrite(d, format!("double {what}"));
    d.notes.push(format!(
        "a term can have only one {what}; `x{c}1{c}2` gives x two"
    ));
    d.help.push(format!(
        "group what belongs together: x{c}{{1{c}2}}, x{c}{{12}} or {{x{c}1}}{c}2"
    ));
    true
}

// ---------------------------------------------------------------------
// Braces

/// Unmatched `}`.
fn unmatched_braces(d: &mut Diagnostic, _: &Context, _: &mut State) -> bool {
    match d.message.as_str() {
        "Too many }'s" | "Extra }, or forgotten \\endgroup" => {
            rewrite(d, "unmatched `}`");
            d.notes
                .push("this `}` closes a group that was never opened".to_owned());
            d.help.push(
                "remove it, add the `{` it is meant to close, or write \\} for a brace in the text"
                    .to_owned(),
            );
            true
        }
        "Extra }, or forgotten $" => {
            rewrite(d, "unmatched `}` in a formula");
            d.notes.push(
                "this `}` closes a group opened before the formula began, or the formula's \
                 closing `$` is missing"
                    .to_owned(),
            );
            d.help
                .push("check the braces and `$` of this formula".to_owned());
            true
        }
        // A group ended (by an \end, a `$`, \endgroup) while a group
        // opened inside it is still open: TeX closed that one first.
        "Missing } inserted" => {
            rewrite(d, "missing `}`");
            d.notes.push(
                "a `{` opened earlier is still open where this group or environment ends"
                    .to_owned(),
            );
            d.help.push(
                "add the `}` where the braced text ends (check the braces of the commands' \
                 arguments before this point)"
                    .to_owned(),
            );
            true
        }
        "Missing \\endgroup inserted" => {
            rewrite(d, "missing \\endgroup");
            d.notes.push(
                "a \\begingroup opened earlier is still open where this group ends".to_owned(),
            );
            d.help
                .push("add the \\endgroup that closes it before this point".to_owned());
            true
        }
        "Missing \\right. inserted" => {
            rewrite(d, "\\left without \\right");
            d.notes.push(
                "a \\left in this formula has no matching \\right before the formula ends"
                    .to_owned(),
            );
            d.help.push(
                "add the \\right delimiter (or \\right. for none) in the same formula, \
                 and in the same line of an alignment"
                    .to_owned(),
            );
            true
        }
        "Extra \\endgroup" | "Extra \\right." | "Extra \\right" => {
            let what = d
                .message
                .trim_start_matches("Extra ")
                .trim_end_matches('.')
                .to_owned();
            rewrite(d, format!("unmatched {what}"));
            let opener = if what == "\\endgroup" {
                "\\begingroup"
            } else {
                "\\left"
            };
            d.notes
                .push(format!("this {what} has no {opener} before it"));
            d.help.push(format!(
                "remove it, or add the {opener} it is meant to close"
            ));
            true
        }
        _ => false,
    }
}

/// "File ended while scanning use of \x", "Paragraph ended before \x was
/// complete": a missing `}`.
fn runaway_argument(d: &mut Diagnostic, ctx: &Context, st: &mut State) -> bool {
    let (command, file_end) =
        if let Some(rest) = d.message.strip_prefix("File ended while scanning ") {
            let cmd = rest.rsplit_once(" of ").map(|(_, c)| c.to_owned());
            (cmd, true)
        } else if let Some(rest) = d.message.strip_prefix("Paragraph ended before ") {
            (rest.strip_suffix(" was complete").map(str::to_owned), false)
        } else {
            return false;
        };
    st.runaway = true;
    st.runaway_par = !file_end;
    let mut definition = d.message.contains("scanning definition of");
    let file = d.file.clone().or_else(|| ctx.main_file());
    let until = if file_end {
        None
    } else {
        d.line.map(|l| Pos {
            line: l,
            col: d.column.unwrap_or(0),
        })
    };
    let opens = file
        .as_ref()
        .and_then(|f| ctx.source(f))
        .map(|t| open_braces(&t, until))
        .unwrap_or_default();
    let public = command.as_deref().filter(|c| !c.contains('@'));
    let found = opens
        .iter()
        .rev()
        .find(|o| public.is_some() && o.command.as_deref() == public)
        .or_else(|| opens.first());
    let mut shown = found
        .and_then(|o| o.command.clone())
        .or_else(|| public.map(str::to_owned));
    // The body of \newcommand{\x}{…}: name the command defined.
    if let (Some(o), Some(f)) = (found, &file)
        && matches!(
            o.command.as_deref(),
            Some(
                "\\newcommand"
                    | "\\renewcommand"
                    | "\\providecommand"
                    | "\\newcommand*"
                    | "\\renewcommand*"
                    | "\\newenvironment"
                    | "\\renewenvironment"
            )
        )
        && let Some(text) = ctx.source(f)
        && let Some(src) = line_of(&text, o.at.line)
    {
        let before: String = src.chars().take(o.at.col).collect();
        let name = before
            .rsplit_once("command{")
            .or_else(|| before.rsplit_once("command*{"))
            .or_else(|| before.rsplit_once("environment{"))
            .and_then(|(_, r)| r.split_once('}'))
            .map(|(n, _)| n.to_owned());
        if let Some(n) = name {
            shown = Some(n);
            definition = true;
        }
    }
    rewrite(
        d,
        match &shown {
            Some(c) if definition => format!("missing `}}` in the definition of {c}"),
            Some(c) => format!("missing `}}` after the argument of {c}"),
            None => "missing `}`".to_owned(),
        },
    );
    if let (Some(o), Some(f)) = (found, &file) {
        locate(d, ctx, f, o.at.line, o.at.col + 1);
        d.notes.push("this `{` is never closed".to_owned());
    }
    if file_end {
        d.notes
            .push("TeX read to the end of the file looking for the `}`".to_owned());
    } else {
        d.notes.push(
            "the paragraph ended (at a blank line or \\par) inside the argument, which this \
             command does not allow"
                .to_owned(),
        );
    }
    d.help.push(if definition {
        "add the `}` where the definition should end".to_owned()
    } else {
        "add the `}` where the argument should end".to_owned()
    });
    true
}

// ---------------------------------------------------------------------
// Structure

/// `\item` outside lists, `\\` with no line to end.
fn lists_and_lines(d: &mut Diagnostic, _: &Context, _: &mut State) -> bool {
    if d.message.starts_with("Lonely \\item") {
        rewrite(d, "\\item outside a list");
        d.notes.push(
            "\\item only works inside itemize, enumerate, description and other lists".to_owned(),
        );
        d.help
            .push("put the items in a list: \\begin{itemize} \\item … \\end{itemize}".to_owned());
        return true;
    }
    if d.message
        .starts_with("Something's wrong--perhaps a missing \\item")
    {
        rewrite(d, "text where an \\item is expected");
        d.notes.push(
            "in a list, text must follow an \\item; LaTeX also says this for `\\\\` where no \
             paragraph has begun"
                .to_owned(),
        );
        d.help
            .push("add \\item before the text, or remove the `\\\\`".to_owned());
        return true;
    }
    if d.message == "There's no line here to end" {
        rewrite(d, "`\\\\` with no line to end");
        d.notes.push(
            "`\\\\` ends a line inside a paragraph; here no paragraph has begun (after a blank \
             line, or at the start of an environment)"
                .to_owned(),
        );
        d.help.push(
            "remove it: a blank line starts a new paragraph, and \\medskip or \\vspace{…} adds space"
                .to_owned(),
        );
        return true;
    }
    false
}

/// Text in the preamble, preamble commands in the document.
fn preamble(d: &mut Diagnostic, _: &Context, _: &mut State) -> bool {
    if d.message == "Missing \\begin{document}" {
        rewrite(d, "text before \\begin{document}");
        d.notes.push(
            "the preamble (before \\begin{document}) is for settings; text and anything that \
             prints must come after \\begin{document}"
                .to_owned(),
        );
        d.help.push(
            "move it after \\begin{document}, or look for a stray character or a misspelt \
             command on this line"
                .to_owned(),
        );
        return true;
    }
    if d.message == "Can be used only in preamble" {
        let cs = marked_cs(d).unwrap_or_else(|| "this command".to_owned());
        rewrite(d, format!("{cs} can only be used in the preamble"));
        d.help.push("move it before \\begin{document}".to_owned());
        return true;
    }
    false
}

/// "Option clash for package x".
fn option_clash(d: &mut Diagnostic, ctx: &Context, _: &mut State) -> bool {
    let Some(pkg) = d
        .message
        .strip_prefix("Option clash for package ")
        .map(str::to_owned)
    else {
        return false;
    };
    rewrite(
        d,
        format!("package {pkg} is loaded twice with different options"),
    );
    let file = d.file.clone().or_else(|| ctx.main_file());
    let mut loads: Vec<(u32, String, usize)> = Vec::new();
    if let Some(f) = &file
        && let Some(text) = ctx.source(f)
    {
        for (i, l) in text.lines().enumerate() {
            let code = code_of(l);
            if (code.contains("\\usepackage") || code.contains("\\RequirePackage"))
                && let Some(end) = find_after(code, &format!("{{{pkg}}}"), 0)
                    .or_else(|| find_after(code, &format!(",{pkg}}}"), 0))
                    .or_else(|| find_after(code, &format!("{{{pkg},"), 0))
            {
                let opts = code
                    .split_once('[')
                    .and_then(|(_, r)| r.split_once(']'))
                    .map(|(o, _)| o.to_owned())
                    .unwrap_or_default();
                loads.push((i as u32 + 1, opts, end));
            }
        }
    }
    let file = file.unwrap_or_default();
    match loads.as_slice() {
        [first, .., last] => {
            locate(d, ctx, &file, last.0, last.2);
            d.notes.push(format!(
                "it is first loaded on line {}{}",
                first.0,
                if first.1.is_empty() {
                    " without options".to_owned()
                } else {
                    format!(" with [{}]", first.1)
                }
            ));
            let mut all: Vec<&str> = loads
                .iter()
                .flat_map(|l| l.1.split(','))
                .map(str::trim)
                .filter(|o| !o.is_empty())
                .collect();
            all.dedup();
            d.help.push(format!(
                "load it once, with all the options: \\usepackage[{}]{{{pkg}}}",
                all.join(",")
            ));
        }
        [one] => {
            locate(d, ctx, &file, one.0, one.2);
            d.notes.push(format!(
                "the class or another package loaded {pkg} before, with other options"
            ));
            d.help.push(format!(
                "pass the options before it is loaded: put \\PassOptionsToPackage{{{}}}{{{pkg}}} \
                 before \\documentclass, and load {pkg} without them",
                one.1
            ));
        }
        [] => {
            d.help.push(format!(
                "pass the options with \\PassOptionsToPackage{{…}}{{{pkg}}} before \\documentclass"
            ));
        }
    }
    true
}

/// The option, kind (`package` or `class`) and name of an error about an
/// option a package or class does not know: LaTeX's "Unknown option `x'
/// for package `p'" (straight quotes from l3keys), or keyval's "x
/// undefined" raised while a package processes its options.
fn unknown_option_of(d: &Diagnostic) -> Option<(String, &'static str, String)> {
    let unquote = |s: &str| s.trim_matches(['`', '\'', '.']).to_owned();
    if let Some(r) = d.message.strip_prefix("Unknown option ") {
        let (opt, owner) = r.split_once(" for ")?;
        let (kind, name) = owner.split_once(' ')?;
        let kind = match kind {
            "package" => "package",
            "class" => "class",
            _ => return None,
        };
        return Some((unquote(opt), kind, unquote(name)));
    }
    if d.origin.as_deref() == Some("Package keyval") {
        let opt = d.message.trim_end_matches('.').strip_suffix(" undefined")?;
        let path = Path::new(d.file.as_deref()?);
        let kind = match path.extension()?.to_str()? {
            "sty" => "package",
            "cls" => "class",
            _ => return None,
        };
        return Some((opt.to_owned(), kind, path.file_stem()?.to_str()?.to_owned()));
    }
    None
}

/// "Unknown option": points at the option where the document gives it and
/// suggests the declared options with a close name.
fn unknown_option(d: &mut Diagnostic, ctx: &Context, _: &mut State) -> bool {
    if d.severity != Severity::Error {
        return false;
    }
    let Some((opt, kind, name)) = unknown_option_of(d) else {
        return false;
    };
    rewrite(d, format!("unknown option `{opt}` for {kind} {name}"));
    d.notes
        .push(format!("{name} does not declare an option called {opt}"));
    let command = if kind == "class" {
        "\\documentclass"
    } else {
        "\\usepackage"
    };
    if let Some(file) = ctx.main_file()
        && let Some(text) = ctx.source(&file)
        && let Some((i, end)) = text.lines().enumerate().find_map(|(i, l)| {
            let code = code_of(l);
            (code.contains(command) && code.contains(&format!("{{{name}}}")))
                .then(|| find_after(code, &opt, 0))
                .flatten()
                .map(|e| (i, e))
        })
    {
        locate(d, ctx, &file, i as u32 + 1, end);
    }
    let similar: Vec<String> = d
        .facts
        .iter()
        .find(|(k, _)| k == "similar_options")
        .map(|(_, v)| v.split(' ').map(|o| format!("`{o}`")).collect())
        .unwrap_or_default();
    if similar.is_empty() {
        d.help.push(format!(
            "check the spelling against the options in the documentation (texdoc {name})"
        ));
    } else {
        d.help
            .push(format!("did you mean {}?", similar.join(" or ")));
    }
    true
}

/// The options a class file declares with `\DeclareOption`.
fn declared_class_options(class: &str) -> Vec<String> {
    let Some(text) = crate::texlive::kpathsea()
        .and_then(|mut k| k.find_file(&format!("{class}.cls"), retex_kpath::FileFormat::Tex))
        .and_then(|p| std::fs::read(p).ok())
    else {
        return Vec::new();
    };
    let text = String::from_utf8_lossy(&text);
    let mut out: Vec<String> = text
        .split("\\DeclareOption{")
        .skip(1)
        .filter_map(|r| r.split_once('}').map(|(o, _)| o.to_owned()))
        .filter(|o| !o.is_empty() && !o.contains(['#', '\\', ' ']))
        .collect();
    out.sort();
    out.dedup();
    out
}

/// "Unused global option(s)": options of \documentclass that neither the
/// class nor a package knows; suggests the class's options with a close
/// name.
fn unused_global_options(d: &mut Diagnostic, ctx: &Context, _: &mut State) -> bool {
    let Some(list) = d
        .message
        .strip_prefix("Unused global option(s): [")
        .and_then(|r| r.split_once(']'))
        .map(|(l, _)| l.to_owned())
    else {
        return false;
    };
    let opts: Vec<&str> = list
        .split(',')
        .map(str::trim)
        .filter(|o| !o.is_empty())
        .collect();
    let quoted: Vec<String> = opts.iter().map(|o| format!("`{o}`")).collect();
    rewrite(
        d,
        format!(
            "no package or class uses the option{} {} of \\documentclass",
            if opts.len() > 1 { "s" } else { "" },
            quoted.join(", ")
        ),
    );
    let Some(file) = ctx.main_file() else {
        return true;
    };
    let Some(text) = ctx.source(&file) else {
        return true;
    };
    let Some((i, line)) = text
        .lines()
        .enumerate()
        .find(|(_, l)| code_of(l).contains("\\documentclass"))
    else {
        return true;
    };
    if let Some(end) = opts.first().and_then(|o| find_after(line, o, 0)) {
        locate(d, ctx, &file, i as u32 + 1, end);
    }
    let class = line
        .split_once("\\documentclass")
        .and_then(|(_, r)| r.split_once('{'))
        .and_then(|(_, r)| r.split_once('}'))
        .map(|(c, _)| c.trim().to_owned());
    let declared = class
        .as_deref()
        .map(declared_class_options)
        .unwrap_or_default();
    for o in &opts {
        let max = if o.chars().count() < 5 { 1 } else { 2 };
        let mut close: Vec<(usize, &String)> = declared
            .iter()
            .map(|c| (edit_distance(o, c), c))
            .filter(|(e, _)| *e > 0 && *e <= max)
            .collect();
        close.sort();
        if let Some((_, c)) = close.first() {
            d.help.push(format!("did you mean `{c}` instead of `{o}`?"));
        }
    }
    if d.help.is_empty() {
        d.help.push(
            "check the spelling; an option for a package can also be given to \\usepackage"
                .to_owned(),
        );
    }
    true
}

/// Commands that take a length.
const LENGTH_COMMANDS: &[&str] = &[
    "\\vspace",
    "\\vspace*",
    "\\hspace",
    "\\hspace*",
    "\\setlength",
    "\\addtolength",
    "\\rule",
    "\\vskip",
    "\\hskip",
    "\\kern",
    "\\parbox",
    "\\makebox",
    "\\framebox",
    "\\raisebox",
    "\\resizebox",
    "\\linespread",
];

/// "Macro ... expands to itself" and "Expansion loop" (retex's own
/// errors, `retex_engine::loops`): their help says what loops and where
/// it was read, and becomes the notes, one per sentence; the limit of
/// the watchdog becomes the help.
fn endless_expansion(d: &mut Diagnostic, _ctx: &Context, _st: &mut State) -> bool {
    let itself = d.message.starts_with("Macro ") && d.message.contains(" expands to itself");
    let watchdog = d.message.starts_with("Expansion loop");
    if !itself && !watchdog {
        return false;
    }
    let text = d
        .help
        .iter()
        // The list of macros (indented) ends a sentence.
        .map(|l| {
            if l.starts_with("  ") {
                format!("{}.", l.trim())
            } else {
                l.trim().to_owned()
            }
        })
        .collect::<Vec<_>>()
        .join(" ");
    d.help.clear();
    d.notes.clear();
    for sentence in text.split_inclusive(". ") {
        let sentence = sentence.trim().trim_end_matches('.');
        if sentence.is_empty() || sentence.starts_with("I'll ") {
            continue;
        }
        if sentence.starts_with("A document that needs more") {
            d.help.push(
                "a document that needs more expansions raises the limit with \
                 --max-expansions=N or RETEX_MAX_EXPANSIONS (0: no limit)"
                    .to_owned(),
            );
            continue;
        }
        d.notes.push(sentence.to_owned());
    }
    if itself && d.message.contains("\\q_no_value") {
        d.help.push(
            "a file the variable was read from is missing: with LaTeX's own variables, \
             the format was built without it (see the warning when it was built)"
                .to_owned(),
        );
    }
    true
}

/// "Missing number", "Illegal unit of measure".
fn numbers_and_units(d: &mut Diagnostic, ctx: &Context, st: &mut State) -> bool {
    if d.message.starts_with("Missing number") {
        st.missing_number = Some((d.file.clone(), d.line, d.column));
        let (cmd, arg) = enclosing_argument(d, ctx).unzip();
        let arg = arg.filter(|a| !a.trim().is_empty());
        let length = cmd.as_deref().is_some_and(|c| LENGTH_COMMANDS.contains(&c));
        let expects = if length { "a length" } else { "a number" };
        rewrite(
            d,
            match (&cmd, &arg) {
                (Some(c), Some(a)) => format!("{c} expects {expects}, not `{a}`"),
                (Some(c), None) => format!("{c} expects {expects}"),
                _ => format!("{expects} is expected here"),
            },
        );
        if length {
            d.help.push(
                "give a number with a unit, such as 1em, 12pt, 5mm or 0.5\\baselineskip".to_owned(),
            );
            if cmd.as_deref().is_some_and(|c| c.starts_with("\\vspace")) {
                d.help.push(
                    "for the standard spaces, use \\smallskip, \\medskip or \\bigskip".to_owned(),
                );
            }
        } else {
            d.help.push("give a number here; a command that should expand to one may be undefined or misspelt".to_owned());
        }
        return true;
    }
    if d.message.starts_with("Illegal unit of measure") {
        rewrite(d, "missing unit");
        d.notes
            .push("a length needs a unit: pt, mm, cm, in, em, ex, bp, …".to_owned());
        d.help
            .push("write e.g. 10pt instead of 10 (0 needs a unit too: 0pt)".to_owned());
        return true;
    }
    false
}

/// The command and text of the braced argument around the diagnostic's
/// position.
fn enclosing_argument(d: &Diagnostic, _: &Context) -> Option<(String, String)> {
    let src = d.source.as_deref()?;
    let col = d.column?;
    let chars: Vec<char> = src.chars().collect();
    let mut col = col.min(chars.len());
    if col > 0 && chars[col - 1] == '}' {
        // TeX stopped reading after the argument's `}`.
        col -= 1;
    }
    let mut depth = 0;
    let mut i = col;
    while i > 0 {
        i -= 1;
        match chars[i] {
            '}' => depth += 1,
            '{' if depth == 0 => {
                let cmd = command_before(std::slice::from_ref(&chars), 0, i)?;
                let mut j = i + 1;
                let mut dd = 0;
                while j < chars.len() && !(chars[j] == '}' && dd == 0) {
                    match chars[j] {
                        '{' => dd += 1,
                        '}' => dd -= 1,
                        _ => {}
                    }
                    j += 1;
                }
                return Some((cmd, chars[i + 1..j].iter().collect()));
            }
            '{' => depth -= 1,
            _ => {}
        }
    }
    None
}

/// Definitions: names already taken, `#` in the wrong place, `\verb` in
/// arguments.
fn definitions(d: &mut Diagnostic, ctx: &Context, _: &mut State) -> bool {
    if let Some(rest) = d.message.strip_prefix("Command ")
        && let Some((name, _)) = rest.split_once(" already defined")
    {
        let name = name.to_owned();
        rewrite(d, format!("{name} is already defined"));
        if let (Some(file), Some(line), Some(src)) = (d.file.clone(), d.line, d.source.clone())
            && let Some(end) = find_after(&src, &name, 0)
        {
            locate(d, ctx, &file, line, end);
        }
        d.notes.push("\\newcommand only defines new commands; this name is taken (by LaTeX, a package or an earlier definition)".to_owned());
        d.help.push(format!(
            "choose another name, or use \\renewcommand{{{name}}} to replace the existing one"
        ));
        return true;
    }
    if let Some(rest) = d
        .message
        .strip_prefix("Illegal parameter number in definition of ")
    {
        let name = rest.to_owned();
        rewrite(
            d,
            format!("the definition of {name} uses an argument it does not have"),
        );
        d.notes
            .push("#1, #2, … refer to the arguments, and the definition declares fewer".to_owned());
        d.help.push(format!("declare the number of arguments: \\newcommand{{{name}}}[2]{{…}}; for a `#` sign in the text, write \\#"));
        return true;
    }
    if d.message.starts_with("\\verb illegal in") {
        rewrite(d, "\\verb cannot be used in the argument of a command");
        d.notes.push("\\verb does not work inside \\footnote, \\section, \\caption and other commands' arguments".to_owned());
        d.help.push("use \\texttt{…} instead (with \\_, \\# and \\& for special characters), or \\path{…} from the url package".to_owned());
        return true;
    }
    false
}

/// Tables and floats.
fn tables_and_floats(d: &mut Diagnostic, _: &Context, _: &mut State) -> bool {
    if d.message
        .starts_with("Extra alignment tab has been changed to \\cr")
    {
        rewrite(d, "too many `&` in this table row");
        d.notes
            .push("the row has more cells than the table has columns".to_owned());
        d.help.push(
            "add a column to the column specification (e.g. {ll} → {lll}), or remove an `&`"
                .to_owned(),
        );
        return true;
    }
    if d.message == "Not in outer par mode" {
        rewrite(d, "a float cannot be placed here");
        d.notes.push(
            "figure and table cannot be inside a box, a minipage, a table cell or another float"
                .to_owned(),
        );
        d.help.push("move the float out; inside a minipage, use \\captionof{figure}{…} from the caption package instead".to_owned());
        return true;
    }
    if d.message.starts_with("Too many unprocessed floats") {
        rewrite(d, "too many figures and tables waiting to be placed");
        d.notes.push("LaTeX could not place the floats as fast as they came, often because of [h] or [t]-only placements".to_owned());
        d.help
            .push("allow more placements with [htbp], or add \\clearpage to flush them".to_owned());
        return true;
    }
    if let Some(ext) = d.message.strip_prefix("Unknown graphics extension: ") {
        let ext = ext.to_owned();
        rewrite(d, format!("retex cannot include {ext} images"));
        d.notes
            .push("retex includes PDF, PNG, JPEG and SVG images".to_owned());
        d.help.push("convert it to PDF, PNG or JPEG".to_owned());
        return true;
    }
    false
}

// ---------------------------------------------------------------------
// References

/// The key and kind of "Reference `x' on page n undefined".
fn undefined_key(message: &str) -> Option<(&str, &str)> {
    for kind in ["Reference", "Citation"] {
        if let Some(rest) = message
            .strip_prefix(kind)
            .and_then(|r| r.strip_prefix(" `"))
            && let Some((key, tail)) = rest.split_once('\'')
            && tail.contains("undefined")
        {
            return Some((kind, key));
        }
    }
    None
}

/// The `.tex` files of the project with their text.
fn project_sources(ctx: &Context) -> Vec<(String, String)> {
    let mut out = Vec::new();
    walk(&ctx.root, 0, &mut |p| {
        if p.extension().is_some_and(|e| e == "tex")
            && let Ok(t) = std::fs::read(p)
        {
            let rel = p.strip_prefix(&ctx.root).unwrap_or(p);
            out.push((
                format!("./{}", rel.display()),
                String::from_utf8_lossy(&t).into_owned(),
            ));
        }
    });
    out
}

/// The `.sty` and `.cls` files of the project with their text.
fn project_packages(ctx: &Context) -> Vec<(String, String)> {
    let mut out = Vec::new();
    walk(&ctx.root, 0, &mut |p| {
        if p.extension().is_some_and(|e| e == "sty" || e == "cls")
            && let Ok(t) = std::fs::read(p)
        {
            let rel = p.strip_prefix(&ctx.root).unwrap_or(p);
            out.push((
                format!("./{}", rel.display()),
                String::from_utf8_lossy(&t).into_owned(),
            ));
        }
    });
    out
}

/// The arguments of `\cmd{…}` in `text`, with their 1-based lines.
fn arguments_of(text: &str, cmd: &str) -> Vec<(String, u32)> {
    let mut out = Vec::new();
    for (i, l) in text.lines().enumerate() {
        let code = code_of(l);
        let mut rest = code;
        while let Some(k) = rest.find(cmd) {
            rest = &rest[k + cmd.len()..];
            let r = rest.trim_start();
            let r = if r.starts_with('[') {
                r.split_once(']').map_or(r, |(_, x)| x)
            } else {
                r
            };
            if let Some(arg) = r
                .strip_prefix('{')
                .and_then(|a| a.split_once('}'))
                .map(|(a, _)| a)
            {
                for a in arg.split(',') {
                    out.push((a.trim().to_owned(), i as u32 + 1));
                }
            }
        }
    }
    out
}

/// The entry keys of the project's `.bib` files.
fn bib_keys(ctx: &Context) -> Vec<String> {
    let mut keys = Vec::new();
    walk(&ctx.root, 0, &mut |p| {
        if p.extension().is_some_and(|e| e == "bib")
            && let Ok(t) = std::fs::read(p)
        {
            let t = String::from_utf8_lossy(&t);
            for entry in t.split('@').skip(1) {
                if let Some((kind, rest)) = entry.split_once(['{', '('])
                    && !kind.trim().eq_ignore_ascii_case("comment")
                    && !kind.trim().eq_ignore_ascii_case("string")
                    && let Some(key) = rest.split(',').next()
                {
                    keys.push(key.trim().to_owned());
                }
            }
        }
    });
    keys
}

/// Undefined references and citations, labels defined twice.
fn references(d: &mut Diagnostic, ctx: &Context, st: &mut State) -> bool {
    if let Some(rest) = d.message.strip_prefix("Label `")
        && let Some((key, _)) = rest.split_once("' multiply defined")
    {
        let key = key.to_owned();
        rewrite(d, format!("label `{key}` is defined more than once"));
        let places: Vec<String> = project_sources(ctx)
            .iter()
            .flat_map(|(f, t)| {
                arguments_of(t, "\\label")
                    .into_iter()
                    .filter(|(k, _)| *k == key)
                    .map(move |(_, l)| format!("{f}:{l}"))
            })
            .collect();
        if let Some(last) = places.last()
            && let Some((f, l)) = last.rsplit_once(':')
            && let Ok(l) = l.parse::<u32>()
            && let Some(text) = ctx.source(f)
            && let Some(src) = line_of(&text, l)
            && let Some(end) = find_after(src, &format!("\\label{{{key}}}"), 0)
        {
            locate(d, ctx, f, l, end);
        }
        if places.len() > 1 {
            d.notes
                .push(format!("\\label{{{key}}} is at {}", places.join(", ")));
        }
        d.help
            .push("give each \\label a different name; \\ref uses the last one".to_owned());
        return true;
    }
    let Some((kind, key)) = undefined_key(&d.message).map(|(k, x)| (k.to_owned(), x.to_owned()))
    else {
        return false;
    };
    st.undefined_refs = true;
    let sources = project_sources(ctx);
    // Mark the \ref or \cite on the reported line.
    if let (Some(file), Some(line)) = (d.file.clone(), d.line)
        && let Some(text) = ctx.source(&file)
        && let Some(src) = line_of(&text, line)
        && let Some(end) = find_key(src, &key)
    {
        locate(d, ctx, &file, line, end);
    }
    if kind == "Reference" {
        rewrite(d, format!("undefined reference `{key}`"));
        let labels: Vec<(String, String, u32)> = sources
            .iter()
            .flat_map(|(f, t)| {
                arguments_of(t, "\\label")
                    .into_iter()
                    .map(move |(k, l)| (k, f.clone(), l))
            })
            .collect();
        if let Some((_, f, l)) = labels.iter().find(|(k, _, _)| *k == key) {
            d.notes.push(format!(
                "\\label{{{key}}} is in {f} (line {l}), but that file is not part of the document"
            ));
            d.help
                .push(format!("include {f} with \\input or \\include"));
            return true;
        }
        let mut close: Vec<&(String, String, u32)> = labels
            .iter()
            .filter(|(k, _, _)| edit_distance(k, &key) <= 2)
            .collect();
        close.sort_by_key(|(k, _, _)| edit_distance(k, &key));
        if let Some((k, f, l)) = close.first() {
            d.help.push(format!(
                "did you mean `{k}`? (\\label{{{k}}} in {f}, line {l})"
            ));
        } else {
            d.notes.push(format!("no \\label{{{key}}} in the document"));
            d.help.push(format!(
                "add \\label{{{key}}} right after the \\section, \\caption or equation it refers to"
            ));
        }
        return true;
    }
    rewrite(d, format!("undefined citation `{key}`"));
    let all: String = sources.iter().map(|(_, t)| t.as_str()).collect();
    let has_bibliography = [
        "\\bibliography{",
        "\\addbibresource",
        "\\begin{thebibliography}",
        "\\printbibliography",
    ]
    .iter()
    .any(|c| all.contains(c));
    if !has_bibliography {
        d.notes.push("the document has no bibliography".to_owned());
        d.help.push(
            "add \\bibliographystyle{plain} and \\bibliography{refs} (for refs.bib) where the \
             references should appear, or use biblatex: \\usepackage{biblatex}, \
             \\addbibresource{refs.bib} and \\printbibliography"
                .to_owned(),
        );
        return true;
    }
    let keys = bib_keys(ctx);
    if keys.contains(&key) {
        d.notes.push(format!(
            "`{key}` is in a .bib file, but not in the bibliography retex read"
        ));
        d.help
            .push("check that \\bibliography or \\addbibresource names that .bib file".to_owned());
        return true;
    }
    let mut close: Vec<&String> = keys
        .iter()
        .filter(|k| edit_distance(k, &key) <= 2)
        .collect();
    close.sort_by_key(|k| edit_distance(k, &key));
    close.dedup();
    if !close.is_empty() {
        d.help.push(format!(
            "did you mean {}?",
            close
                .iter()
                .take(3)
                .map(|k| format!("`{k}`"))
                .collect::<Vec<_>>()
                .join(" or ")
        ));
    } else {
        d.notes
            .push(format!("no entry `{key}` in the project's .bib files"));
        d.help
            .push("check the key against your .bib file".to_owned());
    }
    true
}

// ---------------------------------------------------------------------
// Over- and underfull boxes

/// What TeX's box warnings say.
struct BoxWarning<'a> {
    /// `Overfull` or `Underfull`.
    kind: &'a str,
    /// The amount in pt (too wide), or the badness.
    amount: f64,
    /// The first and last lines of the paragraph.
    lines: Option<(u32, u32)>,
    /// Where: `in paragraph at lines …`, `detected at line …`, ….
    place: &'a str,
}

/// Parses TeX's "Overfull \hbox (…) in paragraph at lines a--b".
fn box_warning(message: &str) -> Option<BoxWarning<'_>> {
    let (kind, rest) = message.split_once(" \\hbox (")?;
    if kind != "Overfull" && kind != "Underfull" {
        return None;
    }
    let amount: f64 = rest
        .trim_start_matches("badness ")
        .split(['p', ')'])
        .next()?
        .parse()
        .ok()?;
    let (_, place) = rest.split_once(") ")?;
    let lines = place.rsplit_once("lines ").and_then(|(_, r)| {
        let (a, b) = r.split_once("--")?;
        Some((a.parse().ok()?, b.parse().ok()?))
    });
    Some(BoxWarning {
        kind,
        amount,
        lines,
        place,
    })
}

/// Shortens `text` around `word` for a note.
fn excerpt(text: &str, word: Option<&str>) -> String {
    let chars: Vec<char> = text.chars().collect();
    if chars.len() <= 70 {
        return text.to_owned();
    }
    let at = word
        .and_then(|w| text.find(w))
        .map_or(0, |i| text[..i].chars().count());
    let start = at.saturating_sub(40);
    let end = (start + 70).min(chars.len());
    format!(
        "{}{}{}",
        if start > 0 { "…" } else { "" },
        chars[start..end].iter().collect::<String>(),
        if end < chars.len() { "…" } else { "" }
    )
}

/// Points `d` at the first occurrence of `word` (or its start) in lines
/// `from..=to` of its file.
fn locate_word(d: &mut Diagnostic, ctx: &Context, from: u32, to: u32, word: &str) {
    let Some(file) = d.file.clone() else { return };
    let Some(text) = ctx.source(&file) else {
        return;
    };
    let probe: String = word.chars().take(12).collect();
    if probe.trim().is_empty() {
        return;
    }
    for n in from..=to {
        if let Some(src) = line_of(&text, n)
            && let Some(end) = find_after(src, &probe, 0)
        {
            let start = end - probe.chars().count();
            locate(d, ctx, &file, n, start + 1);
            return;
        }
    }
}

/// Points `d` at the first of `commands` found in lines `from..=to`.
fn locate_command(d: &mut Diagnostic, ctx: &Context, from: u32, to: u32, commands: &[&str]) {
    let Some(file) = d.file.clone() else { return };
    let Some(text) = ctx.source(&file) else {
        return;
    };
    for n in from..=to {
        if let Some(src) = line_of(&text, n)
            && let Some(end) = commands.iter().find_map(|c| {
                find_after(src, c, 0)
                    .map(|e| e - c.chars().count() + c.find('{').unwrap_or(c.len()))
            })
        {
            locate(d, ctx, &file, n, end);
            return;
        }
    }
}

/// Whether `word` looks like a URL or a file path.
fn is_url_like(word: &str) -> bool {
    word.contains("://") || word.starts_with("www.") || word.matches('/').count() >= 2
}

/// Rewrites over- and underfull hbox warnings.
fn boxes(d: &mut Diagnostic, ctx: &Context, _: &mut State) -> bool {
    let Some(BoxWarning {
        kind,
        amount,
        lines,
        place,
    }) = box_warning(&d.message)
    else {
        return false;
    };
    let in_paragraph = place.starts_with("in paragraph");
    let in_alignment = place.starts_with("in alignment");
    let text = d.fact("text").unwrap_or("").to_owned();
    let overflow = d.fact("overflow").map(str::to_owned);
    let is_box = d.fact("overflow_box").is_some();
    let width: Option<f64> = d.fact("width").and_then(|w| w.parse().ok());
    // A box as wide as the line that the paragraph's indent pushes out.
    let indent: Option<f64> = d
        .fact("indent")
        .and_then(|w| w.parse().ok())
        .filter(|i: &f64| is_box && amount <= i + 0.05);
    let indent_help = |d: &mut Diagnostic, what: &str, i: f64| {
        d.notes.push(format!(
            "the {what} is as wide as the line and starts after the paragraph's indent ({i:.1}pt)"
        ));
        d.help
            .push("start the paragraph with \\noindent, or make it narrower".to_owned());
    };
    let (from, to) = lines.unwrap_or((d.line.unwrap_or(0), d.line.unwrap_or(0)));
    let facts = vec![
        (
            "box".to_owned(),
            if kind == "Overfull" {
                "overfull"
            } else {
                "stretched"
            }
            .to_owned(),
        ),
        ("paragraph".to_owned(), format!("{from}-{to}")),
    ];
    let done = |d: &mut Diagnostic| {
        if in_paragraph {
            d.facts.extend(facts.clone());
        }
        true
    };
    if kind == "Overfull" {
        let pt = format!("{amount:.1}pt");
        if in_alignment {
            rewrite(d, format!("table wider than the text by {pt}"));
            d.help.push(
                "let long cells wrap with p{width} columns (or tabularx's X columns), use a \
                 smaller font (\\small), or scale the table with \\resizebox{\\linewidth}{!}{…}"
                    .to_owned(),
            );
            return done(d);
        }
        let table = is_box
            && d.file
                .as_ref()
                .and_then(|f| ctx.source(f))
                .is_some_and(|t| {
                    (from..=to).any(|n| {
                        line_of(&t, n).is_some_and(|l| {
                            l.contains("\\begin{tabular")
                                || l.contains("\\end{tabular")
                                || l.contains("tblr}")
                                || l.contains("&")
                        })
                    })
                });
        if table {
            rewrite(d, format!("table wider than the text by {pt}"));
            locate_command(d, ctx, from, to, &["\\begin{tabular", "\\begin{array}"]);
            if let Some(i) = indent {
                indent_help(d, "table", i);
                return done(d);
            }
            d.help.push(
                "let long cells wrap with p{width} columns (or tabularx's X columns), use a \
                 smaller font (\\small), or scale the table with \\resizebox{\\linewidth}{!}{…}"
                    .to_owned(),
            );
            return done(d);
        }
        match overflow
            .as_deref()
            .filter(|w| !w.trim().is_empty() && !is_box)
        {
            Some(word) => {
                rewrite(d, format!("`{word}` sticks {pt} into the margin"));
                locate_word(d, ctx, from, to, word);
                if !text.is_empty() && text != word {
                    d.notes
                        .push(format!("the line: “{}”", excerpt(&text, Some(word))));
                }
                let letters = word.chars().filter(|c| c.is_alphabetic()).count();
                if is_url_like(word) {
                    d.help.push(
                        "typeset it with \\url{…} (url or hyperref package): it can break \
                         after / and ."
                            .to_owned(),
                    );
                } else if letters >= 12
                    && word
                        .chars()
                        .all(|c| c.is_alphabetic() || ".,;:!?)".contains(c))
                {
                    let w: String = word.chars().filter(|c| c.is_alphabetic()).collect();
                    d.notes
                        .push(format!("TeX found no place to hyphenate `{w}`"));
                    d.help.push(format!(
                        "mark where it may break with \\- (e.g. {}), or once in the preamble with \
                         \\hyphenation{{…}} using hyphens",
                        hyphen_example(&w)
                    ));
                } else if word.trim_end_matches('-').contains('-') || word.contains('/') {
                    // An explicit hyphen inside the word; one at its end
                    // is TeX's own hyphenation.
                    d.help.push(
                        "TeX only breaks such words at their explicit hyphen or slash; rephrase, \
                         or allow breaks with \\slash or \\allowbreak"
                            .to_owned(),
                    );
                } else if loaded("microtype") {
                    d.help.push(
                        "microtype could not fit it; rephrase the sentence, or allow looser \
                         lines with \\setlength{\\emergencystretch}{1em} in the preamble"
                            .to_owned(),
                    );
                } else {
                    d.help.push(
                        "\\usepackage{microtype} often avoids this by adjusting the spacing; \
                         otherwise rephrase the sentence"
                            .to_owned(),
                    );
                }
            }
            None if is_box => {
                rewrite(d, format!("an image or box is {pt} wider than the line"));
                locate_command(
                    d,
                    ctx,
                    from,
                    to,
                    &[
                        "\\includegraphics",
                        "\\rule",
                        "\\makebox",
                        "\\parbox",
                        "\\begin{minipage}",
                        "\\mbox",
                        "\\fbox",
                        "\\begin{tikzpicture}",
                    ],
                );
                if let Some(w) = width {
                    d.notes.push(format!("the line is {w}pt wide"));
                }
                if let Some(i) = indent {
                    indent_help(d, "box", i);
                } else {
                    d.help.push(
                        "scale it to the line: \\includegraphics[width=\\linewidth]{…}".to_owned(),
                    );
                }
            }
            None => {
                rewrite(d, format!("a line sticks {pt} into the margin"));
                if !text.is_empty() {
                    d.notes
                        .push(format!("the line: “{}”", excerpt(&text, None)));
                }
                d.help.push(if loaded("microtype") {
                    "microtype could not fit it; rephrase, or allow looser lines with \
                     \\setlength{\\emergencystretch}{1em} in the preamble"
                        .to_owned()
                } else {
                    "\\usepackage{microtype} often avoids this; otherwise rephrase".to_owned()
                });
            }
        }
        if amount < 1.0 {
            d.notes
                .push("it is less than 1pt: barely visible".to_owned());
        }
        return done(d);
    }
    // Underfull.
    if text.trim().is_empty() {
        rewrite(d, "empty line made by `\\\\`");
        if let Some(file) = d.file.clone()
            && let Some(src) = ctx.source(&file)
            && let Some((n, end)) = empty_line_break(&src, from, to)
        {
            locate(d, ctx, &file, n, end);
        }
        d.notes.push(
            "`\\\\` twice in a row, or `\\\\` at the end of a paragraph, makes a line with \
             nothing on it"
                .to_owned(),
        );
        d.help.push(
            "for space between lines use \\medskip, \\bigskip or \\vspace{…}; for a new \
             paragraph leave a blank line instead of `\\\\`"
                .to_owned(),
        );
        return done(d);
    }
    if !in_paragraph {
        rewrite(d, "box contents are stretched");
        if !text.is_empty() {
            d.notes.push(format!("the box: “{}”", excerpt(&text, None)));
        }
        d.help
            .push("this only changes spacing; it is usually harmless".to_owned());
        return done(d);
    }
    rewrite(d, "the spaces of this line are stretched too far");
    let first = text
        .split(' ')
        .find(|w| w.chars().count() > 2)
        .unwrap_or(&text)
        .to_owned();
    locate_word(d, ctx, from, to, &first);
    d.notes
        .push(format!("the line: “{}”", excerpt(&text, None)));
    match width {
        Some(w) if w < 200.0 => {
            d.notes.push(format!("the column is only {w}pt wide"));
            d.help.push(
                "in narrow boxes and columns, \\raggedright avoids stretched lines".to_owned(),
            );
        }
        _ => {
            d.help.push(if loaded("microtype") {
                "a word that cannot be hyphenated, or a `\\\\` or \\linebreak that breaks the \
                 line early, often causes this"
                    .to_owned()
            } else {
                "a word that cannot be hyphenated, or a `\\\\` or \\linebreak that breaks the \
                 line early, often causes this; \\usepackage{microtype} also helps"
                    .to_owned()
            });
        }
    }
    done(d)
}

/// A hyphenation example for a long word: a `\-` every few letters.
fn hyphen_example(word: &str) -> String {
    let chars: Vec<char> = word.chars().collect();
    let mut s = String::new();
    for (i, c) in chars.iter().enumerate() {
        if i > 0 && i % 5 == 0 && chars.len() - i > 2 {
            s.push_str("\\-");
        }
        s.push(*c);
    }
    s
}

/// The `\\` that makes an empty line in lines `from..=to`: one followed
/// by another `\\` or by the end of the paragraph. Returns its line and the
/// character offset after it.
fn empty_line_break(text: &str, from: u32, to: u32) -> Option<(u32, usize)> {
    let lines: Vec<&str> = text.lines().collect();
    let mut prev_break = false;
    for n in from..=to.max(from) {
        let l = code_of(lines.get((n as usize).checked_sub(1)?)?);
        let trimmed = l.trim();
        if trimmed.is_empty() {
            if prev_break {
                // `\\` at the end of a paragraph.
                let pl = lines[n as usize - 2];
                return Some((
                    n - 1,
                    pl.rfind("\\\\").map_or(0, |i| pl[..i].chars().count() + 2),
                ));
            }
            continue;
        }
        if prev_break && trimmed.starts_with("\\\\") {
            let i = l.find("\\\\").unwrap_or(0);
            return Some((n, l[..i].chars().count() + 2));
        }
        if let Some(i) = l.find("\\\\\\\\") {
            return Some((n, l[..i].chars().count() + 4));
        }
        prev_break = trimmed.ends_with("\\\\");
    }
    None
}

// ---------------------------------------------------------------------
// Fonts and external programs

/// The font file name of `\font\x=[name.ttf]:…` or `\font\x=name`.
fn font_request(message: &str) -> Option<String> {
    let rest = message.strip_prefix("Font ")?;
    let (_, spec) = rest.split_once('=')?;
    let spec = spec.split(" at ").next()?.split(" not loadable").next()?;
    let name = match spec.strip_prefix('[') {
        Some(r) => r.split(']').next()?,
        None => spec.split(':').next()?,
    };
    Some(name.trim_matches('"').to_owned())
}

/// Font files under the project: those whose stem is `name`.
fn font_files(ctx: &Context, name: &str) -> Vec<PathBuf> {
    let stem = Path::new(name)
        .file_stem()
        .map_or(name.to_owned(), |s| s.to_string_lossy().into_owned());
    let mut found = Vec::new();
    walk(&ctx.root, 0, &mut |p| {
        let ext = p
            .extension()
            .map(|e| e.to_string_lossy().to_lowercase())
            .unwrap_or_default();
        if matches!(ext.as_str(), "ttf" | "otf" | "ttc" | "pfb")
            && p.file_stem()
                .is_some_and(|s| s.to_string_lossy().eq_ignore_ascii_case(&stem))
        {
            found.push(p.to_path_buf());
        }
    });
    found.sort_by_key(|p| p.components().count());
    found
}

/// The font that fontspec reports it cannot find (`The font "TeX Gyre
/// Pagella" cannot be found`), from the diagnostic `d`: as the report
/// gives it (its origin `Package fontspec`), or as the pass's result
/// has it (`Package fontspec Error: ... The font ...`).
pub(crate) fn fontspec_missing(d: &Diagnostic) -> Option<String> {
    const FONT: &str = "The font \"";
    let fontspec = d.origin.as_deref() == Some("Package fontspec")
        || d.message.starts_with("Package fontspec Error");
    let at = d.message.find(FONT).filter(|_| fontspec)?;
    let (name, tail) = d.message[at + FONT.len()..].split_once('"')?;
    tail.trim_start()
        .starts_with("cannot be found")
        .then(|| name.to_owned())
}

/// Fonts that cannot be found, from fontspec or TeX.
fn fonts(d: &mut Diagnostic, ctx: &Context, _: &mut State) -> bool {
    let name = if let Some(name) = fontspec_missing(d) {
        name
    } else if d.message.contains(" not loadable")
        && let Some(name) = font_request(&d.message)
    {
        name
    } else {
        return false;
    };
    rewrite(d, format!("font `{name}` not found"));
    // A TeX font (a TFM file) that a TeX Live package has.
    if !name.contains('.')
        && let crate::texlive::Missing::Package { notes, help } =
            crate::texlive::missing_font(&name)
    {
        d.notes.extend(notes);
        d.help.extend(help);
        return true;
    }
    let found = font_files(ctx, &name);
    if let Some(p) = found.first() {
        let dir = shown_dir(ctx, p);
        let rel = p.strip_prefix(&ctx.root).unwrap_or(p);
        d.notes.push(format!(
            "there is {}, but fonts are looked up next to the document and among the \
             installed fonts, not in subdirectories",
            rel.display()
        ));
        d.help.push(format!(
            "tell fontspec where the files are: add Path={}/ to the font's options, e.g. \
             \\setmainfont{{…}}[Path={}/, …]",
            dir, dir
        ));
        d.help.push(format!(
            "or add the directory to the font search path: TEXFONTS={dir}//: retex … (the \
             final `:` keeps the default path)"
        ));
    } else {
        d.notes.push(
            "fontspec looks for the name among the installed fonts, and for files next to \
             the document"
                .to_owned(),
        );
        let family = name.split(['-', ' ']).next().unwrap_or(&name);
        d.help.push(format!(
            "check the name: `fc-list | grep -i {family}` lists the installed fonts of that family"
        ));
        d.help.push(
            "or put the font files next to the document (or give their directory with Path=…)"
                .to_owned(),
        );
    }
    true
}

/// Packages that run programs (minted, pygmentize).
fn shell_escape(d: &mut Diagnostic, ctx: &Context, st: &mut State) -> bool {
    if d.message.contains("-shell-escape") {
        st.no_shell_escape = true;
        let who = d
            .origin
            .as_deref()
            .and_then(|o| o.strip_prefix("Package "))
            .unwrap_or("this package")
            .to_owned();
        rewrite(d, format!("{who} needs to run external programs"));
        // Point at the line that loads the package.
        if let Some((f, l, end)) = project_sources(ctx)
            .iter()
            .chain(project_packages(ctx).iter())
            .find_map(|(f, t)| {
                t.lines().enumerate().find_map(|(i, line)| {
                    let code = code_of(line);
                    ((code.contains("\\usepackage") || code.contains("\\RequirePackage"))
                        && code.contains(&who))
                    .then(|| find_after(code, &who, 0).map(|e| (f.clone(), i as u32 + 1, e)))
                    .flatten()
                })
            })
        {
            locate(d, ctx, &f, l, end);
        }
        d.notes
            .push("retex does not run programs from the document unless asked to".to_owned());
        d.help
            .push("run retex with --shell-escape (only for documents you trust)".to_owned());
        return true;
    }
    if let Some(rest) = d.message.strip_prefix("You must have `")
        && let Some((program, _)) = rest.split_once('\'')
    {
        let program = program.to_owned();
        rewrite(d, format!("the program `{program}` is not installed"));
        if program == "pygmentize" {
            d.help.push(
                "install Pygments (e.g. `pip install Pygments`), which provides pygmentize"
                    .to_owned(),
            );
        } else {
            d.help
                .push(format!("install {program} and make sure it is on the PATH"));
        }
        return true;
    }
    false
}

/// hyperref's "Token not allowed in a PDF string".
fn pdf_strings(d: &mut Diagnostic, ctx: &Context, _: &mut State) -> bool {
    let Some(rest) = d.message.strip_prefix("Token not allowed in a PDF string") else {
        return false;
    };
    let tok = rest
        .split_once("removing `")
        .and_then(|(_, t)| t.strip_suffix('\''))
        .unwrap_or("")
        .to_owned();
    rewrite(
        d,
        "a title contains commands that cannot go into the PDF bookmarks",
    );
    if let (Some(file), Some(line)) = (d.file.clone(), d.line)
        && let Some(text) = ctx.source(&file)
        && let Some(src) = line_of(&text, line)
        && let Some(end) = [
            "\\section",
            "\\subsection",
            "\\chapter",
            "\\title",
            "\\begin{frame}",
            "\\frametitle",
            "\\part",
            "\\caption",
        ]
        .iter()
        .find_map(|c| find_after(src, c, 0))
    {
        locate(d, ctx, &file, line, end);
    }
    d.notes
        .push(format!("hyperref leaves out of the bookmark text: `{tok}`"));
    d.help.push(
        "give the bookmarks a plain-text version: \\texorpdfstring{<as typeset>}{<plain text>}, \
         e.g. \\section{The \\texorpdfstring{$\\alpha$}{alpha} case}"
            .to_owned(),
    );
    d.facts.push(("pdfstring_token".to_owned(), tok));
    true
}

/// Whether the document is a Beamer presentation.
fn is_beamer(ctx: &Context) -> bool {
    ctx.main_file()
        .and_then(|f| ctx.source(&f))
        .is_some_and(|t| {
            t.lines()
                .take(50)
                .any(|l| l.contains("\\documentclass") && l.contains("{beamer}"))
        })
}

/// The Beamer frame containing line `line` of `text`: the line of its
/// `\begin{frame}` and its title, if any.
fn frame_at(text: &str, line: u32) -> Option<(u32, Option<String>)> {
    let lines: Vec<&str> = text.lines().collect();
    let mut n = (line as usize).min(lines.len());
    while n > 0 {
        n -= 1;
        if let Some(i) = lines[n].find("\\begin{frame}") {
            let rest = &lines[n][i + "\\begin{frame}".len()..];
            let rest = if rest.starts_with('[') {
                rest.split_once(']').map_or("", |(_, r)| r)
            } else {
                rest
            };
            let title = rest
                .strip_prefix('{')
                .and_then(|r| r.split_once('}'))
                .map(|(t, _)| t.to_owned())
                .or_else(|| {
                    lines[n..(line as usize).min(lines.len())]
                        .iter()
                        .find_map(|l| {
                            l.split_once("\\frametitle{")
                                .and_then(|(_, r)| r.split_once('}'))
                                .map(|(t, _)| t.to_owned())
                        })
                });
            return Some((n as u32 + 1, title.filter(|t| !t.trim().is_empty())));
        }
    }
    None
}

/// "Overfull \vbox": slides and pages too full.
fn pages(d: &mut Diagnostic, ctx: &Context, _: &mut State) -> bool {
    let Some(rest) = d.message.strip_prefix("Overfull \\vbox (") else {
        return false;
    };
    let amount: f64 = rest
        .split("pt")
        .next()
        .and_then(|a| a.parse().ok())
        .unwrap_or(0.0);
    let pt = format!("{amount:.1}pt");
    let output = rest.contains("while \\output is active");
    let line = d.line;
    if is_beamer(ctx)
        && let (Some(file), Some(line)) = (d.file.clone(), line)
        && let Some(text) = ctx.source(&file)
        && let Some((begin, title)) = frame_at(&text, line)
    {
        rewrite(
            d,
            match &title {
                Some(t) => format!("slide “{t}” is {pt} too tall"),
                None => format!("a slide is {pt} too tall"),
            },
        );
        if let Some(src) = line_of(&text, begin)
            && let Some(end) = find_after(src, "\\begin{frame}", 0)
        {
            locate(d, ctx, &file, begin, end);
        }
        d.notes
            .push("its content runs off the bottom of the slide".to_owned());
        if amount < 1.0 {
            d.notes
                .push("by less than 1pt: barely visible, usually safe to ignore".to_owned());
        }
        d.help.push(
            "shorten it or split it into two frames; or let beamer scale it down: \
             \\begin{frame}[shrink=5] (or [allowframebreaks] to continue on more slides)"
                .to_owned(),
        );
        return true;
    }
    if output {
        rewrite(d, format!("the page content is {pt} taller than the page"));
        let (table, image) = match (d.file.clone(), line) {
            (Some(file), Some(line)) => ctx
                .source(&file)
                .map_or((false, false), |text| tall_material(&text, line)),
            _ => (false, false),
        };
        if table && !image {
            d.help.push(
                "a table is probably taller than the page: let it continue on the next \
                 page (longtable, xltabular, or tabularray's longtblr instead of tabular), \
                 or split it into two tables"
                    .to_owned(),
            );
        } else {
            d.help.push(
                "an image or table is probably too tall: scale it, e.g. \
                 \\includegraphics[height=0.8\\textheight]{…}, or let a long table \
                 continue on the next page (longtable)"
                    .to_owned(),
            );
        }
    } else {
        rewrite(d, format!("box content is {pt} taller than the box"));
        d.help.push("a minipage or \\parbox with a fixed height holds too much: make it taller or put less in it".to_owned());
    }
    true
}

/// Whether the lines before `line` (where TeX reports a page too tall,
/// often just after what made it so) hold a table and an image.
fn tall_material(text: &str, line: u32) -> (bool, bool) {
    let lines: Vec<&str> = text.lines().collect();
    let end = (line as usize).min(lines.len());
    let start = end.saturating_sub(400);
    let window = lines[start..end].join("\n");
    let table = [
        "\\begin{tabular",
        "\\begin{tblr",
        "\\begin{tabu",
        "\\begin{NiceTabular",
    ]
    .iter()
    .any(|t| window.contains(t));
    (table, window.contains("\\includegraphics"))
}

/// "Font shape `X' undefined using `Y' instead".
fn font_shapes(d: &mut Diagnostic, ctx: &Context, _: &mut State) -> bool {
    let Some(rest) = d.message.strip_prefix("Font shape `") else {
        return false;
    };
    let Some((wanted, tail)) = rest.split_once("' undefined") else {
        return false;
    };
    let used = tail
        .split_once('`')
        .and_then(|(_, r)| r.split_once('\''))
        .map(|(u, _)| u.to_owned());
    let wanted = wanted.to_owned();
    let mut parts = wanted.split('/');
    let (enc, family) = (
        parts.next().unwrap_or("").to_owned(),
        parts.next().unwrap_or("").to_owned(),
    );
    rewrite(
        d,
        match &used {
            Some(u) => format!("font shape `{wanted}` is not available; `{u}` is used instead"),
            None => format!("font shape `{wanted}` is not available"),
        },
    );
    if family.ends_with("(0)") && enc != "TU" {
        let name = family.trim_end_matches("(0)");
        d.notes.push(format!(
            "{name} is loaded with fontspec, which provides it in the TU encoding only; here it is \
             asked for in {enc}, most likely for math (a theme or package that takes the math \
             fonts from the text font)"
        ));
        if is_beamer(ctx) {
            d.help.push(
                "\\usefonttheme{professionalfonts} keeps beamer from changing the math fonts"
                    .to_owned(),
            );
        }
        d.help
            .push("to typeset math with OpenType fonts, load unicode-math".to_owned());
    } else {
        d.notes.push(format!(
            "the {family} fonts have no such series or shape in the {enc} encoding"
        ));
        d.help.push(
            "check the \\fontseries/\\fontshape asked for (e.g. bold small caps), or use a font \
             package that provides it"
                .to_owned(),
        );
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fonts_fontspec_cannot_find() {
        let raw = Diagnostic::new(
            Severity::Error,
            "Package fontspec Error:  (fontspec)                The font \"TeX Gyre \
             Pagella\" cannot be found; this (fontspec) may be but usually is not a fontspec bug."
                .to_owned(),
        );
        assert_eq!(fontspec_missing(&raw).as_deref(), Some("TeX Gyre Pagella"));
        let mut reported = Diagnostic::new(
            Severity::Error,
            "The font \"FiraSans\" cannot be found; this may be...".to_owned(),
        );
        reported.origin = Some("Package fontspec".to_owned());
        assert_eq!(fontspec_missing(&reported).as_deref(), Some("FiraSans"));
        reported.origin = Some("Package other".to_owned());
        assert_eq!(fontspec_missing(&reported), None);
        let other = Diagnostic::new(
            Severity::Error,
            "Package fontspec Error: The font \"X\" is not OpenType".to_owned(),
        );
        assert_eq!(fontspec_missing(&other), None);
    }

    #[test]
    fn what_makes_a_page_too_tall() {
        let table = "\\begin{tabular}{ll}\na & b \\\\\n\\end{tabular}\nafter\n";
        assert_eq!(tall_material(table, 4), (true, false));
        let both = format!("\\includegraphics{{x}}\n{table}");
        assert_eq!(tall_material(&both, 5), (true, true));
        assert_eq!(tall_material("text\n", 1), (false, false));
    }

    #[test]
    fn markup_written_out_in_messages() {
        assert_eq!(
            plain_text("Use the \\texttt {\\textbackslash milestone} command"),
            "Use the \\milestone command"
        );
        assert_eq!(plain_text("\\emph{a \\textbf {b}} c"), "a b c");
        assert_eq!(
            plain_text("the \\texttt{\\textbackslashmilestone} command"),
            "the \\milestone command"
        );
        // Other commands stay.
        assert_eq!(
            plain_text("\\foo {x} and \\texttt"),
            "\\foo {x} and \\texttt"
        );
    }

    #[test]
    fn keys_in_arguments() {
        let line = "Some \\textbff{bold} and \\ref{x}.";
        assert_eq!(find_key(line, "x"), Some(line.find("{x}").unwrap() + 2));
        assert_eq!(find_key("\\cite{a,b}", "b"), Some(9));
        assert_eq!(find_key("see x", "x"), Some(5));
    }

    fn error(origin: Option<&str>, message: &str, help: &[&str]) -> Diagnostic {
        let mut d = Diagnostic::new(Severity::Error, message);
        d.origin = origin.map(str::to_owned);
        d.help = help.iter().map(|s| (*s).to_owned()).collect();
        d
    }

    fn scratch(name: &str) -> PathBuf {
        let root =
            std::env::temp_dir().join(format!("retex-explain-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        root
    }

    #[cfg(unix)]
    #[test]
    fn project_walk_follows_linked_directories() {
        let root = scratch("walk-link");
        let real = scratch("walk-link-real");
        std::fs::write(real.join("logo.pdf"), "").unwrap();
        std::os::unix::fs::symlink(&real, root.join("figures")).unwrap();
        // A link to the project root: the depth limit ends the cycle.
        std::os::unix::fs::symlink(&root, root.join("up")).unwrap();
        let found = find_in_project(&root, "logo.pdf");
        assert_eq!(found.first(), Some(&root.join("figures/logo.pdf")));
        std::fs::remove_dir_all(&root).unwrap();
        std::fs::remove_dir_all(&real).unwrap();
    }

    #[test]
    fn a_package_added_to_the_preamble() {
        let root = scratch("addpackage");
        std::fs::write(
            root.join("paper.tex"),
            "\\documentclass{article}\n\\usepackage{amsmath}\n\\usepackage{hyperref}\n\
             \\begin{document}\n\\textcolor{red}{x}\n\\end{document}\n",
        )
        .unwrap();
        let ctx = Context::new(root.clone(), Some("paper.tex".to_owned()));
        let f = add_package_fix(&ctx, "xcolor").expect("a fix");
        assert_eq!(f.replacement, "\n\\usepackage{xcolor}");
        assert_eq!(f.title.as_deref(), Some("Add \\usepackage{xcolor}"));
        assert_eq!((f.start, f.end), (20, 20));
        let place = f.place.expect("a place");
        assert_eq!(
            (place.file.as_str(), place.line, place.source.as_str()),
            ("./paper.tex", 2, "\\usepackage{amsmath}")
        );
        // Loaded already: no fix.
        assert!(add_package_fix(&ctx, "amsmath").is_none());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn main_file_not_found_by_tex() {
        // TeX's own message (the main file, not on TEXINPUTS), then the
        // fatal error that ends a non-interactive run.
        let root = scratch("main");
        let diags = [
            error(None, "I can't find file `standalone.tex'.", &[]),
            error(
                None,
                "Emergency stop",
                &["*** (job aborted, file error in nonstop mode)"],
            ),
        ];
        let out = explain(&diags, &Context::new(root.clone(), None));
        assert_eq!(out.len(), 1, "{out:?}");
        assert_eq!(out[0].message, "file `standalone.tex` not found");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn missing_theme_found_in_a_subdirectory() {
        let root = scratch("theme");
        std::fs::create_dir_all(root.join("style")).unwrap();
        std::fs::write(root.join("style/beamerthemesocialminds.sty"), "").unwrap();
        let diags = [
            error(
                Some("LaTeX"),
                "File `beamerthemesocialminds.sty' not found.",
                &[],
            ),
            error(
                None,
                "Emergency stop",
                &["*** (cannot \\read from terminal in nonstop modes)"],
            ),
        ];
        let out = explain(&diags, &Context::new(root.clone(), None));
        assert_eq!(out.len(), 1, "{out:?}");
        assert_eq!(out[0].message, "Beamer theme `socialminds` not found");
        assert!(
            out[0].notes[1].contains("it exists in ./style"),
            "{:?}",
            out[0].notes
        );
        assert!(
            out[0].help[0].contains("ensure_path('TEXINPUTS', './style//');"),
            "{:?}",
            out[0].help
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    /// An image named with its extension and a directory: the places
    /// looked in, with the `\graphicspath` directories of the preamble.
    #[test]
    fn missing_image_with_extension_and_graphicspath() {
        let root = scratch("image-ext");
        std::fs::write(
            root.join("paper.tex"),
            "\\documentclass{article}\n\\usepackage{graphicx}\n\
             \\graphicspath{{images/}{figures/}} % \\graphicspath{{old/}}\n\
             \\begin{document}\n\\includegraphics{intro/robots.pdf}\n\\end{document}\n",
        )
        .unwrap();
        let mut d = error(Some("LaTeX"), "File `intro/robots.pdf' not found.", &[]);
        d.file = Some("./paper.tex".to_owned());
        d.line = Some(5);
        d.source = Some("\\includegraphics{intro/robots.pdf}".to_owned());
        let ctx = || Context::new(root.clone(), Some("paper.tex".to_owned()));
        let out = explain(std::slice::from_ref(&d), &ctx());
        assert_eq!(out[0].message, "image `intro/robots.pdf` not found");
        let looked = "retex looked for intro/robots.pdf next to the document and in the \
                      \\graphicspath directories images/, figures/";
        assert_eq!(out[0].notes, [looked]);
        // The drawing the PDF is made from.
        std::fs::create_dir_all(root.join("figures/intro")).unwrap();
        std::fs::write(root.join("figures/intro/robots.svg"), "").unwrap();
        let out = explain(&[d], &ctx());
        assert_eq!(
            out[0].notes,
            [
                looked,
                "there is figures/intro/robots.svg, of the same name with another extension: if \
                 intro/robots.pdf is made from it, make it before the build"
            ]
        );
        assert!(out[0].help.is_empty(), "{:?}", out[0].help);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn missing_package_with_a_similar_name() {
        let root = scratch("pkg");
        std::fs::write(root.join("mystyle.sty"), "").unwrap();
        let diags = [error(Some("LaTeX"), "File `mystlye.sty' not found.", &[])];
        let out = explain(&diags, &Context::new(root.clone(), None));
        assert_eq!(out[0].message, "package `mystlye` not found");
        assert_eq!(out[0].help[0], "did you mean mystyle.sty?");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn latex_tails_are_dropped() {
        let mut d = error(
            None,
            "LaTeX Error: Environment foo undefined.  See the LaTeX manual or LaTeX Companion for explanation. Type  H <return>  for immediate help",
            &[],
        );
        normalize(&mut d);
        assert_eq!(d.message, "Environment foo undefined");
        assert_eq!(d.origin.as_deref(), Some("LaTeX"));
    }

    #[test]
    fn unclosed_braces() {
        let text = "a \\textbf{b \\{ {c} % {\n\\frac{1}{2\nx";
        let open = open_braces(text, None);
        assert_eq!(open.len(), 2, "{open:?}");
        assert_eq!(open[0].command.as_deref(), Some("\\textbf"));
        assert_eq!(open[0].at, Pos { line: 1, col: 9 });
        assert_eq!(open[1].command.as_deref(), Some("\\frac"));
    }

    #[test]
    fn command_calls() {
        assert_eq!(
            command_call("Half is \\frac{1}{2} of", "\\frac", 13).as_deref(),
            Some("\\frac{1}{2}")
        );
    }

    #[test]
    fn distances() {
        assert_eq!(edit_distance("kitten", "sitting"), 3);
        assert_eq!(edit_distance("abc", "abc"), 0);
    }

    #[test]
    fn no_bibliography_warnings_after_a_bib_error() {
        let ctx = Context::new(std::env::temp_dir(), None);
        let warn = |m: &str| Diagnostic::new(Severity::Warning, m);
        let diags = [
            warn("Citation 'a' on page 1 undefined on input line 5."),
            warn("Empty bibliography on input line 6."),
            warn("There were undefined references."),
            warn("Please (re)run Biber on the file: bb and rerun LaTeX afterwards."),
            warn("Overfull \\hbox (3.0pt too wide) in paragraph at lines 3--4"),
        ];
        let mut error = Diagnostic::new(Severity::Error, "entry not closed before `@article`");
        error.origin = Some("biber".to_owned());
        let all = with_tools(&diags, &[error.clone()], &ctx);
        assert_eq!(all.len(), 2, "{all:?}");
        assert_eq!(all[1], error);
        // Without the error, they stay.
        assert_eq!(with_tools(&diags, &[], &ctx).len(), 5);
    }

    /// `\%` does not start a comment.
    #[test]
    fn arguments_after_a_percent_sign() {
        let text = "\\caption{50\\%}\\label{fig:a}\n\\\\% \\label{no}\n\\label{b} % \\label{no}\n";
        let found = arguments_of(text, "\\label");
        assert_eq!(found, [("fig:a".to_owned(), 1), ("b".to_owned(), 3)]);
    }
}
