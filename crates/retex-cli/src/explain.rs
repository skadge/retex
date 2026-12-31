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

mod boxes;
mod braces;
mod commands;
mod entries;
mod files;
mod fonts;
mod math;
mod pages;
mod references;
mod source;
mod structure;

pub use files::edit_distance;
pub(crate) use fonts::fontspec_missing;

use crate::Category;
use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use boxes::boxes;
use braces::{runaway_argument, unmatched_braces};
use commands::{ended_by, environments, undefined_command, unknown_environment};
use files::{file_not_found, missing_file, missing_svg, unreadable_image};
use fonts::{font_shapes, fonts, shell_escape};
use math::{missing_dollar, scripts, special_characters};
use pages::{pages, pdf_strings};
use references::references;
use retex_engine::diag::{Diagnostic, Severity};
use retex_lsp::lint::TitleCase;
use structure::{
    definitions, endless_expansion, lists_and_lines, numbers_and_units, option_clash, preamble,
    tables_and_floats, unknown_option, unused_global_options,
};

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

/// Rewords a message it recognises; whether it did.
type Rule = fn(&mut Diagnostic, &Context, &mut State) -> bool;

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
        let from_tex = crate::category::of_tex_message(&d);
        let rules: &[(Rule, Option<Category>)] = &[
            (missing_file, Some(Category::Files)),
            (unreadable_image, Some(Category::Files)),
            (tagging, None),
            (missing_svg, Some(Category::Files)),
            (undefined_command, Some(Category::Commands)),
            (unknown_environment, Some(Category::Commands)),
            (missing_dollar, Some(Category::Structure)),
            (special_characters, Some(Category::Structure)),
            (unmatched_braces, Some(Category::Structure)),
            (runaway_argument, Some(Category::Structure)),
            (environments, Some(Category::Structure)),
            (lists_and_lines, Some(Category::Structure)),
            (preamble, Some(Category::Structure)),
            (unknown_option, Some(Category::Packages)),
            (unused_global_options, Some(Category::Packages)),
            (option_clash, Some(Category::Packages)),
            (scripts, Some(Category::Structure)),
            (numbers_and_units, None),
            (endless_expansion, Some(Category::Commands)),
            (definitions, Some(Category::Commands)),
            (tables_and_floats, None),
            (references, None),
            (boxes, None),
            (pages, None),
            (fonts, Some(Category::Fonts)),
            (font_shapes, Some(Category::Fonts)),
            (shell_escape, None),
            (pdf_strings, None),
        ];
        let rule = rules.iter().find(|r| r.0(&mut d, ctx, &mut st));
        if rule.is_none() {
            split_long(&mut d);
            tex_help(&mut d);
        }
        if d.fact(retex_engine::diag::CATEGORY).is_none()
            && let Some(c) = rule.and_then(|r| r.1).or(from_tex)
        {
            crate::category::set(&mut d, c);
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

#[cfg(test)]
mod tests {
    use super::commands::add_package_fix;
    #[cfg(unix)]
    use super::files::find_in_project;
    use super::fonts::fontspec_missing;
    use super::math::command_call;
    use super::pages::tall_material;
    use super::references::arguments_of;
    use super::source::find_key;
    use super::source::{Pos, open_braces};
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
