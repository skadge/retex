//! Hints about the document's source (default output mode): things that are
//! not errors to TeX but often give a wrong or poor result, from a list of
//! common LaTeX pitfalls (`$$` display math, `eqnarray`, `\bf`, straight
//! quotes, `x^10`, `Figure \ref{…}` without a tie, …).
//!
//! The rules look at the text of the document's own `.tex` files, line by
//! line, outside comments and verbatim environments, and know whether a
//! position is in math mode only roughly (`$…$`, `\(…\)`, `\[…\]` and the
//! usual math environments). They stay on the safe side: a hint that is
//! wrong is worse than a hint not given.

mod engine;

use std::path::Path;

use retex_diag::{Diagnostic, Fix, Severity};

use engine::{EngineTests, written_for_lua};

pub use crate::bibhints::TitleCase;

/// A hint: where, what, how to fix it.
pub struct Hint {
    /// The file, as shown (`./chapter.tex`).
    pub file: String,
    /// 1-based.
    pub line: u32,
    /// The source line.
    pub source: String,
    /// The 0-based character offset just after the marked text.
    pub column: usize,
    /// What is wrong.
    pub message: String,
    /// What to do instead.
    pub help: String,
    /// The marked text, from and to 0-based character offsets, when it
    /// is known exactly (for editors; the terminal output guesses it from
    /// `column`).
    pub span: Option<(usize, usize)>,
    /// A change of the source line that does what `help` says.
    pub fix: Option<Fix>,
    /// When the fix changes several lines: the (1-based) line where the
    /// text it replaces ends, `fix.end` being an offset in that line (it
    /// starts at `fix.start` in the hint's line). Moving a package.
    pub fix_end_line: Option<u32>,
    /// Whether it may not apply to the document (capitals in a title, for
    /// a style that may lowercase them): listed after the others, and
    /// grouped by kind.
    pub minor: bool,
    /// What it is about: the name of a `retex::Category`.
    pub category: &'static str,
}

impl Hint {
    /// The hint as a diagnostic, for printing.
    pub fn diagnostic(&self) -> Diagnostic {
        let mut d = Diagnostic::new(Severity::Warning, self.message.clone());
        d.file = Some(self.file.clone());
        d.line = Some(self.line);
        d.source = Some(self.source.clone());
        d.column = Some(self.column);
        d.help = vec![self.help.clone()];
        let category = (retex_diag::CATEGORY.to_owned(), self.category.to_owned());
        d.facts.push(category);
        // A fix of one line only.
        if self.fix_end_line.is_none() {
            d.fixes = self.fix.iter().cloned().collect();
        }
        d
    }

    /// The hint, about `category` instead of the typography.
    fn about(mut self, category: &'static str) -> Hint {
        self.category = category;
        self
    }

    /// The hint marking the characters `start..end`.
    fn span(mut self, start: usize, end: usize) -> Hint {
        self.span = Some((start, end));
        self
    }

    /// The hint with a fix: characters `start..end` replaced by
    /// `replacement`.
    fn fix(mut self, start: usize, end: usize, replacement: impl Into<String>) -> Hint {
        let fix = Fix::new(start, end, replacement);
        self.fix = Some(match retex_diag::fix_title(&self.help) {
            Some(t) => fix.titled(t),
            None => fix,
        });
        self
    }
}

/// Math environments (their content is math).
const MATH_ENVIRONMENTS: &[&str] = &[
    "equation",
    "equation*",
    "align",
    "align*",
    "gather",
    "gather*",
    "multline",
    "multline*",
    "eqnarray",
    "eqnarray*",
    "displaymath",
    "math",
    "flalign",
    "flalign*",
    "alignat",
    "alignat*",
];

/// Environments whose content is not LaTeX text.
const VERBATIM_ENVIRONMENTS: &[&str] = &[
    "verbatim",
    "verbatim*",
    "lstlisting",
    "minted",
    "comment",
    "Verbatim",
    "filecontents",
    "filecontents*",
    "tikzpicture",
    "luacode",
    "luacode*",
];

/// Words before a \ref that a tie should join to it.
const REFERENCE_WORDS: &[&str] = &[
    "Figure",
    "Fig.",
    "Figures",
    "Table",
    "Tables",
    "Section",
    "Sec.",
    "Sections",
    "Chapter",
    "Chapters",
    "Equation",
    "Eq.",
    "Eqs.",
    "Appendix",
    "Theorem",
    "Lemma",
    "Definition",
    "Corollary",
    "Proposition",
    "Algorithm",
    "Listing",
    "Line",
    "Page",
    "page",
    "figure",
    "table",
    "section",
    "chapter",
    "equation",
    "appendix",
];

/// Commands whose argument is not text (URLs, paths, code).
const RAW_ARGUMENT_COMMANDS: &[&str] = &[
    "texttt",
    "code",
    "url",
    "href",
    "path",
    "lstinline",
    "mintinline",
    "includegraphics",
    "input",
    "include",
    "label",
    "ref",
    "cite",
    "eqref",
    "cref",
    "Cref",
    "autoref",
    "bibliography",
    "addbibresource",
    "usepackage",
    "documentclass",
    "lipsum",
    "hypersetup",
    "definecolor",
    "verb",
];

/// Functions typeset with a command in math.
const MATH_FUNCTIONS: &[&str] = &[
    "sin", "cos", "tan", "cot", "sec", "csc", "arcsin", "arccos", "arctan", "sinh", "cosh", "tanh",
    "log", "ln", "exp", "max", "min", "lim", "det", "arg", "sup", "inf", "gcd",
];

/// The source of one line with what the rules need to know about each
/// character.
struct Line<'a> {
    file: &'a str,
    number: u32,
    text: &'a str,
    chars: Vec<char>,
    /// Whether each character is in math mode.
    math: Vec<bool>,
    /// The length of the line without its comment.
    code: usize,
}

impl Line<'_> {
    fn hint(&self, end: usize, message: impl Into<String>, help: impl Into<String>) -> Hint {
        Hint {
            file: self.file.to_owned(),
            line: self.number,
            source: self.text.to_owned(),
            column: end,
            message: message.into(),
            help: help.into(),
            span: None,
            fix: None,
            fix_end_line: None,
            minor: false,
            category: "typography",
        }
    }

    /// The source text of characters `start..end` (not masked).
    fn raw(&self, start: usize, end: usize) -> String {
        self.text.chars().skip(start).take(end - start).collect()
    }

    /// Whether the code part of the line contains `s` at character `i`.
    fn at(&self, i: usize, s: &str) -> bool {
        let n = s.chars().count();
        i + n <= self.code && self.chars[i..i + n].iter().copied().eq(s.chars())
    }

    /// Whether character `i` follows a backslash (is part of a control
    /// symbol or word).
    fn escaped(&self, i: usize) -> bool {
        let mut k = i;
        while k > 0 && self.chars[k - 1].is_ascii_alphabetic() {
            k -= 1;
        }
        k > 0 && self.chars[k - 1] == '\\'
    }
}

/// The hints for the document, starting at its main file and following
/// `\input` and `\include` of files in the project. The verbatim
/// environments the project defines, in those files or in its own
/// packages, are left alone too.
pub fn hints(root: &Path, main: &str) -> Vec<Hint> {
    hints_with(root, main, None)
}

/// [`hints`], with what a build found out about the case of titles in
/// the bibliography (from the styles it read), if anything; otherwise
/// the source tells ([`title_case`]). Hints about the `.bib` files'
/// data come before those about capitals in titles.
pub fn hints_with(root: &Path, main: &str, case: Option<TitleCase>) -> Vec<Hint> {
    let mut files = vec![main.to_owned()];
    let mut seen = Vec::new();
    let mut sources = Vec::new();
    let mut verbatim = Vec::new();
    // The project's packages and styles, for the case of titles.
    let mut styles: Vec<String> = Vec::new();
    while let Some(f) = files.pop() {
        if seen.contains(&f) || seen.len() > 50 {
            continue;
        }
        seen.push(f.clone());
        let path = root.join(&f);
        let path = if path.exists() {
            path
        } else {
            path.with_extension("tex")
        };
        let Ok(bytes) = std::fs::read(&path) else {
            continue;
        };
        let text = String::from_utf8_lossy(&bytes).into_owned();
        verbatim.extend(verbatim_environments(&text));
        for package in package_loads(&text) {
            if let Ok(bytes) = std::fs::read(root.join(format!("{}.sty", package.name))) {
                let sty = String::from_utf8_lossy(&bytes).into_owned();
                verbatim.extend(verbatim_environments(&sty));
                styles.push(sty);
            }
            // The project's own biblatex styles.
            if package.name == "biblatex" {
                for o in package.options.split(',') {
                    if let Some((_, v)) = o.split_once('=') {
                        for ext in ["bbx", "cbx"] {
                            if let Ok(b) = std::fs::read(root.join(format!("{}.{ext}", v.trim()))) {
                                styles.push(String::from_utf8_lossy(&b).into_owned());
                            }
                        }
                    }
                }
            }
        }
        let shown = if f.starts_with("./") || f.starts_with('/') {
            f.clone()
        } else {
            format!("./{}", path.strip_prefix(root).unwrap_or(&path).display())
        };
        for inc in included_files(&text) {
            files.push(inc);
        }
        sources.push((shown, text, f == main));
    }
    let mut out = Vec::new();
    let case = case.unwrap_or_else(|| {
        let texts: Vec<&str> = sources
            .iter()
            .map(|(_, t, _)| t.as_str())
            .chain(styles.iter().map(String::as_str))
            .collect();
        title_case(&texts)
    });
    let mut bibs: Vec<String> = Vec::new();
    for (shown, text, is_main) in &sources {
        file_hints_into(shown, text, *is_main, &verbatim, &mut out);
        for b in bib_files(text) {
            if !bibs.contains(&b) {
                bibs.push(b);
            }
        }
    }
    // The project's own `.bib` files (not those of the TeX tree).
    for b in bibs {
        if let Ok(bytes) = std::fs::read(root.join(&b)) {
            let shown = format!("./{b}");
            out.extend(crate::bibhints::hints_after_build(
                &shown,
                &String::from_utf8_lossy(&bytes),
                case,
            ));
        }
    }
    // Capitals in titles last: they may not matter for the style.
    out.sort_by_key(|h| h.minor);
    out
}

/// The packages `\usepackage` loads (`a`, `b` of `\usepackage[x]{a,b}`):
/// those of the project are read for its verbatim environments.
pub fn local_packages(text: &str) -> Vec<String> {
    package_loads(text).into_iter().map(|p| p.name).collect()
}

/// A package that `\usepackage` or `\RequirePackage` loads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PackageLoad {
    /// Its name (`b` of `\usepackage[x]{a,b}`).
    pub name: String,
    /// The options of the command, as written (`x`), comments left out.
    pub options: String,
    /// The line (1-based) of the command's last character: its `}`, or
    /// the `]` of a date after it.
    pub end_line: u32,
}

/// The code of `text` without its comments, each character with its
/// line (1-based).
fn code_chars(text: &str) -> Vec<(char, u32)> {
    let mut out = Vec::new();
    for (n, l) in text.lines().enumerate() {
        let chars: Vec<char> = l.chars().collect();
        let code = crate::scan::code_end(&chars);
        let line = n as u32 + 1;
        out.extend(chars[..code].iter().map(|&c| (c, line)));
        out.push(('\n', line));
    }
    out
}

/// The packages `text` loads with `\usepackage` and `\RequirePackage`,
/// in order, their options and names possibly spread over several lines.
pub fn package_loads(text: &str) -> Vec<PackageLoad> {
    let chars = code_chars(text);
    let at = |i: usize, s: &str| {
        let n = s.chars().count();
        i + n <= chars.len() && chars[i..i + n].iter().map(|c| c.0).eq(s.chars())
    };
    let skip_space = |mut i: usize| {
        while i < chars.len() && chars[i].0.is_whitespace() {
            i += 1;
        }
        i
    };
    // The text from `i` (an opening `open`) to its `close`, and the
    // index of that.
    let group = |i: usize, open: char, close: char| -> Option<(String, usize)> {
        if chars.get(i)?.0 != open {
            return None;
        }
        let mut depth = 0usize;
        let mut s = String::new();
        for (k, &(c, _)) in chars.iter().enumerate().skip(i + 1) {
            if c == close && depth == 0 {
                return Some((s, k));
            }
            match c {
                '{' => depth += 1,
                '}' => depth = depth.saturating_sub(1),
                _ => {}
            }
            s.push(c);
        }
        None
    };
    let mut out = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let cmd = ["\\usepackage", "\\RequirePackage"]
            .into_iter()
            .find(|c| at(i, c));
        let Some(cmd) = cmd else {
            i += 1;
            continue;
        };
        i += cmd.len();
        if chars.get(i).is_some_and(|c| c.0.is_ascii_alphabetic()) {
            continue;
        }
        let mut j = skip_space(i);
        let mut options = String::new();
        if let Some((o, end)) = group(j, '[', ']') {
            options = o;
            j = skip_space(end + 1);
        }
        let Some((names, end)) = group(j, '{', '}') else {
            continue;
        };
        let mut last = end;
        // A date: `\usepackage{x}[2020/01/01]`.
        let k = skip_space(end + 1);
        if let Some((_, e)) = group(k, '[', ']')
            && chars[end..e].iter().filter(|c| c.0 == '\n').count() == 0
        {
            last = e;
        }
        for n in names.split(',').map(str::trim).filter(|n| !n.is_empty()) {
            out.push(PackageLoad {
                name: n.to_owned(),
                options: options.clone(),
                end_line: chars[last].1,
            });
        }
        i = end + 1;
    }
    out
}

/// The environments `text` defines whose content is verbatim: with
/// fancyvrb's `\DefineVerbatimEnvironment`, tcolorbox's `\newtcblisting`
/// (and its variants), listings' `\lstnewenvironment`, or a
/// `\newenvironment` (`\NewDocumentEnvironment`...) that begins with
/// `\VerbatimEnvironment`, as fancyvrb asks of environments that wrap
/// its own.
pub fn verbatim_environments(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let name_after = |rest: &str| -> Option<String> {
        let r = rest.trim_start();
        let r = r
            .strip_prefix('[')
            .map_or(r, |r| r.split_once(']').map_or("", |(_, x)| x));
        let (name, _) = r.trim_start().strip_prefix('{')?.split_once('}')?;
        let name = name.trim().trim_start_matches('\\');
        (!name.is_empty()).then(|| name.to_owned())
    };
    for cmd in [
        "\\DefineVerbatimEnvironment",
        "\\newtcblisting",
        "\\renewtcblisting",
        "\\NewTCBListing",
        "\\DeclareTCBListing",
        "\\lstnewenvironment",
    ] {
        for (i, _) in text.match_indices(cmd) {
            out.extend(name_after(&text[i + cmd.len()..]));
        }
    }
    for cmd in [
        "\\newenvironment",
        "\\renewenvironment",
        "\\NewDocumentEnvironment",
        "\\RenewDocumentEnvironment",
    ] {
        for (i, _) in text.match_indices(cmd) {
            let rest = &text[i + cmd.len()..];
            // The start of the definition: its first lines.
            let head: String = rest.lines().take(4).collect::<Vec<_>>().join("\n");
            if head.contains("\\VerbatimEnvironment") {
                out.extend(name_after(rest.strip_prefix('*').unwrap_or(rest)));
            }
        }
    }
    out
}

/// The files `\input{…}` and `\include{…}` name.
pub fn included_files(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for l in text.lines() {
        let code = crate::scan::code_of(l);
        for cmd in ["\\input{", "\\include{", "\\subfile{"] {
            let mut rest = code;
            while let Some(i) = rest.find(cmd) {
                rest = &rest[i + cmd.len()..];
                if let Some((name, _)) = rest.split_once('}') {
                    out.push(name.trim().to_owned());
                }
            }
        }
    }
    out
}

/// The hints of one file, shown as `file`; `is_main`: the document's main
/// file (hints about the preamble).
/// `verbatim`: the verbatim environments the project defines (see
/// [`verbatim_environments`]).
/// A `.bib` file has hints of its own ([`crate::bibhints`], for a style
/// that may set titles in sentence case; see [`project_hints`]); other
/// files that are not LaTeX source (`.sty`, `.lua`, data files) have none:
/// the hints are about text and markup in a document.
pub fn file_hints(file: &str, text: &str, is_main: bool, verbatim: &[String]) -> Vec<Hint> {
    project_hints(file, text, is_main, verbatim, TitleCase::Sentence)
}

/// The hints of one file of a project ([`file_hints`]); `case`: whether
/// the project's bibliography style changes the case of titles (see
/// [`title_case`]), for the hints about capitals in a `.bib` file's
/// titles.
pub fn project_hints(
    file: &str,
    text: &str,
    is_main: bool,
    verbatim: &[String],
    case: TitleCase,
) -> Vec<Hint> {
    let mut out = Vec::new();
    if is_bib(file) {
        return crate::bibhints::hints(file, text, case);
    }
    if is_document_source(file) {
        file_hints_into(file, text, is_main, verbatim, &mut out);
    }
    out
}

/// Whether `file` is a `.bib` file.
pub fn is_bib(file: &str) -> bool {
    let name = file.rsplit(['/', '\\']).next().unwrap_or(file);
    name.rsplit_once('.')
        .is_some_and(|(b, e)| !b.is_empty() && e.eq_ignore_ascii_case("bib"))
}

/// The line (1-based) of the main file `text` after which
/// `\usepackage{name}` goes: that of the last `\usepackage` of its
/// preamble, else that of its `\documentclass`. `None` when it loads
/// the package already, or has no `\documentclass` before
/// `\begin{document}`.
pub fn package_insertion(text: &str, name: &str) -> Option<u32> {
    let chars = code_chars(text);
    let code: String = chars.iter().map(|c| c.0).collect();
    let char_at = |byte: usize| code[..byte].chars().count();
    let begin = crate::scan::find_begin(&code, "document")?;
    let begin_line = chars[char_at(begin)].1;
    let class = code[..begin].find("\\documentclass")?;
    // The end of `\documentclass[...]{...}`: its first `}` after the `{`
    // of its argument (the options may be over several lines).
    let mut i = class + "\\documentclass".len();
    let rest = &code[i..begin];
    let after_options = match rest.trim_start().strip_prefix('[') {
        Some(r) => {
            let close = r.find(']')?;
            i += rest.len() - r.len() + close + 1;
            &code[i..begin]
        }
        None => rest,
    };
    let close = after_options.find('}')?;
    let class_line = chars[char_at(i + close)].1;
    let loads: Vec<PackageLoad> = package_loads(text)
        .into_iter()
        .filter(|p| p.end_line < begin_line)
        .collect();
    if loads.iter().any(|p| p.name == name) {
        return None;
    }
    // hyperref comes last, except for the packages that follow it.
    let before = match loads.iter().position(|p| p.name == "hyperref") {
        Some(h) if !AFTER_HYPERREF.contains(&name) => &loads[..h],
        _ => &loads[..],
    };
    Some(
        before
            .iter()
            .map(|p| p.end_line)
            .filter(|&l| l >= class_line)
            .max()
            .unwrap_or(class_line),
    )
}

/// Whether `text` loads biblatex.
pub fn uses_biblatex(text: &str) -> bool {
    local_packages(text)
        .iter()
        .any(|p| p == "biblatex" || p == "biblatex-chicago")
}

/// The biblatex styles of TeX Live whose `.bbx` or `.cbx` files, or the
/// files they load, call `\MakeSentenceCase` (found by reading them):
/// with these, capitals in titles may be lowercased.
const SENTENCE_CASE_STYLES: &[&str] = &[
    "acmnumeric",
    "ajc2020unofficial",
    "apa",
    "apa6",
    "bath",
    "biblatex-cse",
    "chicago-authordate",
    "chicago-authordate-trad",
    "chicago-authordate-trad16",
    "chicago-notes",
    "chinese-cajhss",
    "chinese-cajhssay",
    "chinese-css",
    "chinese-erj",
    "chinese-jmw",
    "chinese-molc",
    "hustthesis",
    "ieee",
    "ieee-alphabetic",
    "mla",
    "mla-new",
    "mla-strict",
    "mla7",
    "phys",
    "thuthesis-author-year",
    "thuthesis-bachelor",
    "thuthesis-numeric",
    "unified",
    "univie-ling",
    "windycity",
];

/// Whether `text` calls biblatex's `\MakeSentenceCase` (or its starred
/// form) outside comments.
pub fn calls_sentence_case(text: &str) -> bool {
    text.contains("\\MakeSentenceCase")
        && code_chars(text)
            .into_iter()
            .map(|c| c.0)
            .collect::<String>()
            .contains("\\MakeSentenceCase")
}

/// Whether the bibliography style of a document whose source files (and
/// local packages and styles) are `texts` changes the case of titles,
/// as far as the source tells:
///
/// * a `\MakeSentenceCase` in the source (biblatex's
///   `\DeclareFieldFormat{titlecase}{\MakeSentenceCase*{#1}}`), or a
///   biblatex style known to call it: [`TitleCase::Sentence`];
/// * biblatex otherwise: [`TitleCase::AsWritten`], as its standard
///   styles print titles as written;
/// * BibTeX (`\bibliography` or `\bibliographystyle` without biblatex):
///   [`TitleCase::Sentence`], as the standard styles and most others
///   apply `change.case$` to titles;
/// * neither: [`TitleCase::Unknown`].
pub fn title_case(texts: &[&str]) -> TitleCase {
    if texts.iter().any(|t| calls_sentence_case(t)) {
        return TitleCase::Sentence;
    }
    let loads: Vec<PackageLoad> = texts.iter().flat_map(|t| package_loads(t)).collect();
    if loads.iter().any(|p| p.name == "biblatex-chicago") {
        return TitleCase::Sentence;
    }
    if let Some(p) = loads.iter().find(|p| p.name == "biblatex") {
        let mut styles = p.options.split(',').filter_map(|o| {
            let (k, v) = o.split_once('=')?;
            matches!(k.trim(), "style" | "bibstyle" | "citestyle").then(|| v.trim())
        });
        if styles.any(|s| SENTENCE_CASE_STYLES.contains(&s)) {
            return TitleCase::Sentence;
        }
        return TitleCase::AsWritten;
    }
    let bibtex = |t: &&str| {
        let code: String = code_chars(t).into_iter().map(|c| c.0).collect();
        code.contains("\\bibliography{") || code.contains("\\bibliographystyle{")
    };
    if texts.iter().any(bibtex) {
        return TitleCase::Sentence;
    }
    TitleCase::Unknown
}

/// The `.bib` files `text` names (`\bibliography{a,b}`,
/// `\addbibresource{x.bib}`), with their extension.
pub fn bib_files(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for l in text.lines() {
        let code = crate::scan::code_of(l);
        for cmd in ["\\bibliography{", "\\addbibresource{", "\\addglobalbib{"] {
            let mut rest = code;
            while let Some(i) = rest.find(cmd) {
                rest = &rest[i + cmd.len()..];
                if let Some((names, _)) = rest.split_once('}') {
                    for n in names.split(',').map(str::trim).filter(|n| !n.is_empty()) {
                        out.push(if is_bib(n) {
                            n.to_owned()
                        } else {
                            format!("{n}.bib")
                        });
                    }
                }
            }
        }
    }
    out
}

/// Whether `file` is the source of a document's text: `.tex`, `.ltx`,
/// `.latex`, or a name without an extension (`\input{chapter}`).
pub fn is_document_source(file: &str) -> bool {
    let name = file.rsplit(['/', '\\']).next().unwrap_or(file);
    match name.rsplit_once('.') {
        None => true,
        Some(("", _)) => false,
        Some((_, ext)) => matches!(ext.to_ascii_lowercase().as_str(), "tex" | "ltx" | "latex"),
    }
}

fn file_hints_into(file: &str, text: &str, is_main: bool, defined: &[String], out: &mut Vec<Hint>) {
    let german = text.contains("ngerman") || text.contains("{german}");
    let lua = written_for_lua(text);
    // Plain TeX, where \over and \centerline are the way to go.
    let latex = !text.contains("\\bye") && (!is_main || text.contains("\\documentclass"));
    let mut in_math_env = 0usize;
    let mut verbatim: Option<String> = None;
    let mut in_document = !is_main || crate::scan::find_begin(text, "document").is_none();
    let mut inline = false;
    // In a figure or table: whether its \caption was seen, and a \label
    // seen before it.
    let mut in_float = false;
    let mut float_caption = false;
    let mut float_label: Option<Hint> = None;
    let mut packages: Vec<Loaded> = Vec::new();
    let mut tests = EngineTests::default();
    // TeX reads nothing after \end{document} in the main file.
    let mut ended = false;
    for (n, raw) in text.lines().enumerate() {
        if ended {
            break;
        }
        let number = n as u32 + 1;
        if let Some(name) = &verbatim {
            if crate::scan::has_end(raw, name) {
                verbatim = None;
            }
            continue;
        }
        let chars: Vec<char> = raw.chars().collect();
        let code = crate::scan::code_end(&chars);
        // Math mode of each character (roughly).
        let mut math = vec![false; chars.len()];
        let mut i = 0;
        while i < code {
            let rest = &chars[i..code];
            let starts = |s: &str| rest.iter().copied().take(s.chars().count()).eq(s.chars());
            if (starts("\\begin") || starts("\\end"))
                && let rest = rest.iter().collect::<String>()
                && let Some((begin, name, _)) = crate::scan::environment(&rest)
            {
                let name = name.to_owned();
                if begin
                    && (VERBATIM_ENVIRONMENTS.contains(&name.as_str()) || defined.contains(&name))
                {
                    verbatim = Some(name);
                    break;
                }
                if MATH_ENVIRONMENTS.contains(&name.as_str()) {
                    if begin {
                        in_math_env += 1;
                    } else {
                        in_math_env = in_math_env.saturating_sub(1);
                    }
                }
                if name == "document" {
                    if begin || !is_main {
                        in_document = begin;
                    } else {
                        ended = true;
                    }
                }
                if matches!(name.as_str(), "figure" | "figure*" | "table" | "table*") {
                    in_float = begin;
                    float_caption = false;
                    float_label = None;
                }
            }
            // \verb|...$...|: its argument opens and closes no math.
            if starts("\\verb") && !chars.get(i + 5).is_some_and(|c| c.is_alphabetic()) {
                let mut j = i + 5;
                if chars.get(j) == Some(&'*') {
                    j += 1;
                }
                if let Some(&delim) = chars.get(j).filter(|_| j < code) {
                    let close = chars[j + 1..]
                        .iter()
                        .position(|&c| c == delim)
                        .map_or(chars.len(), |k| j + 2 + k);
                    for m in &mut math[i..close.min(chars.len())] {
                        *m = inline || in_math_env > 0;
                    }
                    i = close;
                    continue;
                }
            }
            if chars[i] == '\\'
                && i + 1 < code
                && matches!(chars[i + 1], '$' | '%' | '\\' | '{' | '}' | '&' | '#' | '_')
            {
                math[i] = inline || in_math_env > 0;
                math[i + 1] = math[i];
                i += 2;
                continue;
            }
            if starts("\\(") || starts("\\[") {
                inline = true;
            } else if starts("\\)") || starts("\\]") {
                inline = false;
            } else if chars[i] == '$' {
                if starts("$$") {
                    i += 1;
                }
                inline = !inline;
            }
            math[i] = inline || in_math_env > 0;
            i += 1;
        }
        if verbatim.is_some() {
            continue;
        }
        let chars = mask_raw_arguments(chars, code);
        let line = Line {
            file,
            number,
            text: raw,
            chars,
            math,
            code,
        };
        package_hints(&line, lua, &mut tests, out);
        if !in_document {
            preamble_hints(&line, &mut packages, out);
            continue;
        }
        text_hints(&line, german, latex, out);
        // \label before \caption in a float: \ref then gives the section's
        // number.
        if in_float {
            let label = find(&line, "\\label{");
            let caption = find(&line, "\\caption");
            if let Some(end) = label
                && !float_caption
                && caption.is_none_or(|c| c > end)
            {
                // The label is masked: its brace from the source.
                let close = line
                    .text
                    .chars()
                    .take(line.code)
                    .skip(end)
                    .position(|c| c == '}')
                    .map_or(end, |k| end + k + 1);
                float_label = Some(
                    line.hint(
                        close,
                        "\\label before \\caption: \\ref gives the section number, not the figure's",
                        "put \\label after (or inside) \\caption",
                    )
                    .about("references").span(end - "\\label{".len(), close),
                );
            }
            if caption.is_some() {
                out.extend(float_label.take());
                float_caption = true;
            }
        }
    }
    hyperref_order(file, text, &packages, out);
}

/// `chars` with the arguments of commands that take URLs, paths, keys or
/// code, typewriter text (`\texttt{…}`, `{\ttfamily …}`) and `\verb|…|`
/// replaced by spaces, so that the text rules do not look into them; also
/// optional arguments `[…]`.
fn mask_raw_arguments(mut chars: Vec<char>, code: usize) -> Vec<char> {
    let mut i = 0;
    while i < code {
        if chars[i] == '\\' {
            let name: String = chars[i + 1..code]
                .iter()
                .take_while(|c| c.is_ascii_alphabetic())
                .collect();
            let mut j = i + 1 + name.len();
            // `\ttfamily` and `\tt`: typewriter text to the end of the
            // group, where straight quotes and the like are meant.
            if matches!(name.as_str(), "ttfamily" | "tt") {
                let mut depth = 0i32;
                let start = j;
                while j < code {
                    match chars[j] {
                        '{' => depth += 1,
                        '}' if depth == 0 => break,
                        '}' => depth -= 1,
                        _ => {}
                    }
                    j += 1;
                }
                for c in &mut chars[start..j] {
                    *c = ' ';
                }
                i = j;
                continue;
            }
            // `\verb|…|`, and `\lstinline|…|` with a delimiter.
            let delimited = name == "verb"
                || (name == "lstinline" && j < code && !matches!(chars[j], '{' | '['));
            if name == "verb" && chars.get(j) == Some(&'*') {
                j += 1;
            }
            if delimited && j < code {
                let delim = chars[j];
                let end = chars[j + 1..code]
                    .iter()
                    .position(|&c| c == delim)
                    .map_or(code, |k| j + 2 + k);
                for c in &mut chars[j..end] {
                    *c = ' ';
                }
                i = end;
                continue;
            }
            if RAW_ARGUMENT_COMMANDS.contains(&name.as_str()) {
                // Optional arguments, then the first braced one.
                loop {
                    while j < code && chars[j] == ' ' {
                        j += 1;
                    }
                    let (open, close) = match chars.get(j) {
                        Some('[') => ('[', ']'),
                        Some('{') => ('{', '}'),
                        _ => break,
                    };
                    let mut depth = 0;
                    let start = j;
                    while j < code {
                        if chars[j] == open {
                            depth += 1;
                        } else if chars[j] == close {
                            depth -= 1;
                            if depth == 0 {
                                break;
                            }
                        }
                        j += 1;
                    }
                    for c in &mut chars[start + 1..j.min(code)] {
                        *c = ' ';
                    }
                    j += 1;
                    if open == '{' {
                        break;
                    }
                }
                i = j;
                continue;
            }
            i += 1 + name.len().max(1);
            continue;
        }
        i += 1;
    }
    chars
}

/// The character offset after the first `s` in the code of `line`.
fn find(line: &Line, s: &str) -> Option<usize> {
    (0..line.code)
        .find(|&i| line.at(i, s))
        .map(|i| i + s.chars().count())
}

/// A package that a `\usepackage` of the preamble loads. Offsets count
/// characters of its line.
struct Loaded {
    name: String,
    /// 1-based.
    line: u32,
    /// The name.
    start: usize,
    end: usize,
    /// The command, `\usepackage` to its closing brace (or the bracket
    /// of a date after it).
    command: (usize, usize),
    /// The options with their brackets (`[colorlinks]`), or nothing.
    options: String,
    /// What goes when the package alone leaves the command's list: the
    /// name with the comma before it (after it, for the first name).
    in_list: (usize, usize),
    /// The length of the line without its comment.
    code: usize,
}

/// Hints about the preamble: package order.
fn preamble_hints(line: &Line, packages: &mut Vec<Loaded>, _: &mut [Hint]) {
    // The unmasked text: package names are arguments.
    let code: String = line.text.chars().take(line.code).collect();
    let chars = |bytes: usize| code[..bytes].chars().count();
    let mut at = 0;
    while let Some(i) = code[at..].find("\\usepackage") {
        let begin = at + i;
        at = begin + "\\usepackage".len();
        let mut j = at + (code[at..].len() - code[at..].trim_start().len());
        let mut options = "";
        if code[j..].starts_with('[') {
            let Some(k) = code[j..].find(']') else {
                break;
            };
            options = &code[j..=j + k];
            j += k + 1;
        }
        if !code[j..].starts_with('{') {
            continue;
        }
        let Some(close) = code[j..].find('}') else {
            break;
        };
        let mut end = j + close + 1;
        // A date: `\usepackage{a}[2020/01/01]`.
        if code[end..].starts_with('[')
            && let Some(k) = code[end..].find(']')
        {
            end += k + 1;
        }
        // The names, as byte ranges.
        let mut names = Vec::new();
        let mut from = j + 1;
        for name in code[j + 1..j + close].split(',') {
            let start = from + (name.len() - name.trim_start().len());
            names.push((name.trim(), start, start + name.trim().len()));
            from += name.len() + 1;
        }
        for (k, &(name, start, stop)) in names.iter().enumerate() {
            let in_list = match (k.checked_sub(1).map(|p| names[p]), names.get(k + 1)) {
                (Some((_, _, prev)), _) => (prev, stop),
                (None, Some(&(_, next, _))) => (start, next),
                (None, None) => (begin, end),
            };
            packages.push(Loaded {
                name: name.to_owned(),
                line: line.number,
                start: chars(start),
                end: chars(stop),
                command: (chars(begin), chars(end)),
                options: options.to_owned(),
                in_list: (chars(in_list.0), chars(in_list.1)),
                code: line.code,
            });
        }
        at = end;
    }
}

/// Packages that may (or must) come after hyperref.
const AFTER_HYPERREF: &[&str] = &[
    "cleveref",
    "hypcap",
    "bookmark",
    "glossaries",
    "glossaries-extra",
    "amsrefs",
    "algorithm",
    "hyperxmp",
    "doi",
    "autonum",
    "linguex",
    "uri",
    "hypernat",
    "attachfile2",
];

/// hyperref should be loaded last, cleveref after it.
fn hyperref_order(file: &str, text: &str, packages: &[Loaded], out: &mut Vec<Hint>) {
    let Some(h) = packages.iter().position(|p| p.name == "hyperref") else {
        return;
    };
    let lines: Vec<&str> = text.lines().collect();
    let hint = |p: &Loaded, message: String, help: &str| Hint {
        file: file.to_owned(),
        line: p.line,
        source: lines.get(p.line as usize - 1).unwrap_or(&"").to_string(),
        column: p.end,
        message,
        help: help.to_owned(),
        span: Some((p.start, p.end)),
        fix: None,
        fix_end_line: None,
        minor: false,
        category: "packages",
    };
    let newline = if text.contains("\r\n") { "\r\n" } else { "\n" };
    if let Some(c) = packages[..h].iter().position(|p| p.name == "cleveref") {
        let mut hint = hint(
            &packages[c],
            "cleveref is loaded before hyperref".to_owned(),
            "load cleveref after hyperref, or its references are not links",
        );
        // After hyperref's line.
        let last = packages.iter().rposition(|p| p.line == packages[h].line);
        if let Some(last) = last {
            hint.move_fix(
                &lines,
                newline,
                packages,
                &[c],
                last,
                "Load cleveref after hyperref",
            );
        }
        out.push(hint);
    }
    let follows = |p: &Loaded| AFTER_HYPERREF.contains(&p.name.as_str());
    let later = packages[h + 1..].iter().filter(|p| !follows(p)).count();
    if later >= 2 {
        let mut hint = hint(
            &packages[h],
            format!("hyperref is loaded before {later} other packages"),
            "hyperref should be loaded last (except cleveref and a few others), as it \
             changes commands of the packages loaded before it",
        );
        // After the line of the last package that goes before it; the
        // packages that follow hyperref and are loaded before that line
        // move with it.
        let t = packages.iter().rposition(|p| !follows(p)).unwrap_or(h);
        let last = packages
            .iter()
            .rposition(|p| p.line == packages[t].line)
            .unwrap_or(t);
        let moved: Vec<usize> = std::iter::once(h)
            .chain((h + 1..=last).filter(|&i| follows(&packages[i])))
            .collect();
        hint.move_fix(
            &lines,
            newline,
            packages,
            &moved,
            last,
            "Load hyperref last",
        );
        out.push(hint);
    }
}

impl Hint {
    /// The hint with a fix that moves the packages `moved` (in their
    /// order, each with its options) to new lines after the line of
    /// package `after`. The fix replaces the lines from the first moved
    /// package's (the hint's) to that line.
    fn move_fix(
        &mut self,
        lines: &[&str],
        newline: &str,
        packages: &[Loaded],
        moved: &[usize],
        after: usize,
        title: &str,
    ) {
        let first = packages[moved[0]].line;
        let last = packages[after].line;
        if first != self.line || last < first || lines.len() < last as usize {
            return;
        }
        // What leaves each line, and the commands that go.
        let mut removed: Vec<Vec<(usize, usize)>> = vec![Vec::new(); (last - first + 1) as usize];
        let mut commands: Vec<(u32, String)> = Vec::new();
        for &i in moved {
            let p = &packages[i];
            let chars: Vec<char> = lines[p.line as usize - 1].chars().collect();
            let whole = packages
                .iter()
                .enumerate()
                .filter(|(_, q)| q.line == p.line && q.command == p.command)
                .all(|(j, _)| moved.contains(&j));
            let cut = if whole { p.command } else { p.in_list };
            let r = &mut removed[(p.line - first) as usize];
            if r.contains(&cut) {
                continue;
            }
            r.push(cut);
            let command = if whole {
                chars[p.command.0..p.command.1].iter().collect()
            } else {
                format!("\\usepackage{}{{{}}}", p.options, p.name)
            };
            commands.push((p.line, command));
        }
        // Two names next to each other in a list: their cuts overlap
        // (rare; no fix).
        for r in &mut removed {
            r.sort();
            if r.windows(2).any(|w| w[0].1 > w[1].0) {
                return;
            }
        }
        let indent: String = lines[last as usize - 1]
            .chars()
            .take_while(|c| c.is_whitespace())
            .collect();
        let mut block: Vec<String> = Vec::new();
        let mut moved_lines: Vec<String> = Vec::new();
        for n in first..=last {
            let line = lines[n as usize - 1];
            let mut chars: Vec<char> = line.chars().collect();
            let cuts = &removed[(n - first) as usize];
            let code = packages
                .iter()
                .find(|p| p.line == n)
                .map_or(chars.len(), |p| p.code);
            let mut here: Vec<String> = commands
                .iter()
                .filter(|(l, _)| *l == n)
                .map(|(_, c)| format!("{indent}{c}"))
                .collect();
            if cuts.is_empty() {
                block.push(line.to_owned());
                continue;
            }
            let comment: String = chars[code..].iter().collect();
            for &(a, b) in cuts.iter().rev() {
                chars.drain(a..b);
            }
            let left = code - cuts.iter().map(|(a, b)| b - a).sum::<usize>();
            if chars[..left].iter().all(|c| c.is_whitespace()) {
                // Nothing left but a comment: it goes with the package.
                if !comment.trim().is_empty()
                    && let Some(l) = here.last_mut()
                {
                    l.push(' ');
                    l.push_str(comment.trim());
                }
            } else {
                let rest: String = chars.into_iter().collect();
                block.push(rest.trim_end().to_owned());
            }
            moved_lines.append(&mut here);
        }
        block.append(&mut moved_lines);
        let end = lines[last as usize - 1].chars().count();
        self.fix = Some(Fix::new(0, end, block.join(newline)).titled(title));
        self.fix_end_line = Some(last);
    }
}

/// What a fix of an obsolete package's `\usepackage` does.
#[derive(Clone, Copy)]
enum Replace {
    /// No fix: the replacement has other commands or options.
    No,
    /// The package's name becomes this one, the options stay.
    Name(&'static str),
    /// The whole command, when it loads this package alone and without
    /// options, becomes this text.
    Command(&'static str),
}

/// An obsolete package and what replaces it.
struct Obsolete {
    name: &'static str,
    /// The replacement, as the message names it.
    new: &'static str,
    /// Why, and what to change, in one line.
    help: &'static str,
    /// The help for a document written for LuaLaTeX (one that loads
    /// fontspec), where it differs.
    lua_help: Option<&'static str>,
    replace: Replace,
    /// The message, for a package that is not obsolete but has a
    /// better replacement.
    message: Option<&'static str>,
}

const fn obsolete(name: &'static str, new: &'static str, help: &'static str) -> Obsolete {
    Obsolete {
        name,
        new,
        help,
        lua_help: None,
        replace: Replace::No,
        message: None,
    }
}

/// Obsolete packages, from l2tabu (the list of obsolete commands and
/// packages, in TeX Live's documentation), CTAN's topic "obsolete" and
/// the packages' own descriptions. A fix only where the replacement takes
/// the same commands and options.
const OBSOLETE_PACKAGES: &[Obsolete] = &[
    obsolete(
        "subfigure",
        "subcaption",
        "subfigure is unmaintained and conflicts with hyperref; with subcaption, a part is a \
         subfigure environment or a \\subcaptionbox instead of \\subfigure",
    ),
    obsolete(
        "subfig",
        "subcaption",
        "subfig is unmaintained and conflicts with hyperref; with subcaption, a part is a \
         subfigure environment or a \\subcaptionbox instead of \\subfloat",
    ),
    obsolete(
        "epsfig",
        "graphicx",
        "epsfig is kept for documents written for psfig; with graphicx, \
         \\epsfig{file=x,width=w} is \\includegraphics[width=w]{x}",
    ),
    obsolete(
        "psfig",
        "graphicx",
        "with graphicx, \\psfig{file=x,width=w} is \\includegraphics[width=w]{x}",
    ),
    obsolete(
        "a4",
        "the class option a4paper",
        "the versions of a4 differ in their layout; the paper size is the class option \
         a4paper (\\documentclass[a4paper]{…}), other margins are set with geometry",
    ),
    obsolete(
        "a4wide",
        "the class option a4paper",
        "the versions of a4wide differ in their layout; the paper size is the class option \
         a4paper (\\documentclass[a4paper]{…}), wider text with geometry \
         (\\usepackage[margin=2.5cm]{geometry})",
    ),
    Obsolete {
        message: Some("package fullpage sets fixed margins, geometry sets them for any paper"),
        ..obsolete(
            "fullpage",
            "geometry",
            "fullpage sets all four margins to 1 inch (1.5 cm with its option cm); \
             \\usepackage[margin=1in]{geometry} sets the same",
        )
    },
    Obsolete {
        lua_help: Some(
            "times sets the text fonts only, as 8-bit fonts; with fontspec, \
             \\setmainfont{TeX Gyre Termes}, and \\setmathfont{TeX Gyre Termes Math} with \
             unicode-math",
        ),
        ..obsolete(
            "times",
            "newtx or TeX Gyre Termes",
            "times sets no math fonts (PSNFSS calls it obsolete); for pdflatex \
             \\usepackage{newtxtext,newtxmath}, for LuaLaTeX fontspec's \
             \\setmainfont{TeX Gyre Termes}",
        )
    },
    Obsolete {
        lua_help: Some(
            "palatino sets the text fonts only, as 8-bit fonts; with fontspec, \
             \\setmainfont{TeX Gyre Pagella}, and \\setmathfont{TeX Gyre Pagella Math} with \
             unicode-math",
        ),
        ..obsolete(
            "palatino",
            "newpx or TeX Gyre Pagella",
            "palatino sets no math fonts (PSNFSS calls it obsolete); for pdflatex \
             \\usepackage{newpxtext,newpxmath}, for LuaLaTeX fontspec's \
             \\setmainfont{TeX Gyre Pagella}",
        )
    },
    Obsolete {
        lua_help: Some(
            "pslatex is for 8-bit fonts; with fontspec, \\setmainfont{TeX Gyre Termes}, and \
             \\setmathfont{TeX Gyre Termes Math} with unicode-math",
        ),
        ..obsolete(
            "pslatex",
            "newtx or TeX Gyre Termes",
            "pslatex does not work with the T1 encoding and sets a condensed Courier; for \
             pdflatex \\usepackage{newtxtext,newtxmath}, for LuaLaTeX fontspec's \
             \\setmainfont{TeX Gyre Termes}",
        )
    },
    obsolete(
        "mathptm",
        "mathptmx",
        "mathptmx is the successor of mathptm",
    ),
    obsolete(
        "mathpple",
        "mathpazo",
        "mathpple lacks symbols and takes some from the Euler fonts; mathpazo is its successor",
    ),
    Obsolete {
        lua_help: Some(
            "utopia is for 8-bit fonts; with fontspec, \\setmainfont{Erewhon}, an OpenType \
             font based on Utopia",
        ),
        ..obsolete(
            "utopia",
            "fourier",
            "fourier is the successor of utopia, with math fonts; for LuaLaTeX, fontspec's \
             \\setmainfont{Erewhon}, an OpenType font based on Utopia",
        )
    },
    Obsolete {
        lua_help: Some(
            "remove it: LuaLaTeX's default font is Latin Modern, with the accented letters \
             as single characters",
        ),
        ..obsolete(
            "ae",
            "lmodern",
            "ae builds accented letters from two characters, which a PDF reader cannot \
             search or copy; for pdflatex \\usepackage{lmodern} with \
             \\usepackage[T1]{fontenc}, for LuaLaTeX nothing (Latin Modern is its default)",
        )
    },
    Obsolete {
        lua_help: Some(
            "remove it: LuaLaTeX's default font is Latin Modern, with the accented letters \
             as single characters",
        ),
        ..obsolete(
            "aecompl",
            "lmodern",
            "aecompl completes the ae fonts; for pdflatex \\usepackage{lmodern} with \
             \\usepackage[T1]{fontenc}, for LuaLaTeX nothing (Latin Modern is its default)",
        )
    },
    obsolete(
        "doublespace",
        "setspace",
        "setspace replaces doublespace, with \\doublespacing, \\onehalfspacing and \
         \\setstretch{…}",
    ),
    Obsolete {
        replace: Replace::Name("fancyhdr"),
        ..obsolete(
            "fancyheadings",
            "fancyhdr",
            "load fancyhdr instead; fancyheadings is now a stub that loads it \
             (\\headrulewidth is set with \\renewcommand there)",
        )
    },
    obsolete(
        "scrpage2",
        "scrlayer-scrpage",
        "KOMA-Script no longer has scrpage2; its successor scrlayer-scrpage is described in \
         the KOMA-Script guide (scrguide)",
    ),
    obsolete(
        "caption2",
        "caption",
        "caption (version 3) replaces caption2; caption's documentation describes the \
         commands and options that changed",
    ),
    obsolete(
        "glossary",
        "glossaries",
        "glossaries is the successor by the same author; its documentation describes the \
         move from glossary",
    ),
    Obsolete {
        replace: Replace::Command("\\usepackage[T1]{fontenc}"),
        ..obsolete(
            "t1enc",
            "fontenc with T1",
            "write \\usepackage[T1]{fontenc}; it selects the same encoding",
        )
    },
    obsolete(
        "isolatin1",
        "inputenc",
        "save the file in UTF-8, LaTeX's default input encoding since 2018; a Latin-1 file \
         needs \\usepackage[latin1]{inputenc} under pdflatex",
    ),
    obsolete(
        "isolatin",
        "inputenc",
        "save the file in UTF-8, LaTeX's default input encoding since 2018; a Latin-1 file \
         needs \\usepackage[latin1]{inputenc} under pdflatex",
    ),
    obsolete(
        "umlaut",
        "inputenc",
        "save the file in UTF-8, LaTeX's default input encoding since 2018; a Latin-1 file \
         needs \\usepackage[latin1]{inputenc} under pdflatex",
    ),
    obsolete(
        "floatfig",
        "floatflt or wrapfig",
        "floatfig was written for LaTeX 2.09 and does not work with current LaTeX; floatflt \
         is its successor, wrapfig an alternative",
    ),
];

/// A `\usepackage` or `\RequirePackage` on one line.
struct PackageCommand {
    /// Character offsets of the command, from its backslash to after its
    /// `}`.
    start: usize,
    end: usize,
    options: String,
    /// The names, with the character offsets of each.
    names: Vec<(String, usize, usize)>,
}

/// The `\usepackage` and `\RequirePackage` commands of the code of
/// `line` that end on it.
fn package_commands(line: &Line) -> Vec<PackageCommand> {
    let chars: Vec<char> = line.text.chars().take(line.code).collect();
    let n = chars.len();
    let at = |i: usize, s: &str| {
        let k = s.chars().count();
        i + k <= n && chars[i..i + k].iter().copied().eq(s.chars())
    };
    let mut out = Vec::new();
    let mut i = 0;
    while i < n {
        let Some(cmd) = ["\\usepackage", "\\RequirePackage"]
            .into_iter()
            .find(|c| at(i, c))
        else {
            i += 1;
            continue;
        };
        let start = i;
        let mut j = i + cmd.len();
        i = j;
        if chars.get(j).is_some_and(|c| c.is_ascii_alphabetic()) {
            continue;
        }
        while j < n && chars[j] == ' ' {
            j += 1;
        }
        let mut options = String::new();
        if chars.get(j) == Some(&'[') {
            let Some(close) = (j..n).find(|&k| chars[k] == ']') else {
                break;
            };
            options = chars[j + 1..close].iter().collect();
            j = close + 1;
            while j < n && chars[j] == ' ' {
                j += 1;
            }
        }
        if chars.get(j) != Some(&'{') {
            continue;
        }
        let Some(close) = (j..n).find(|&k| chars[k] == '}') else {
            break;
        };
        let mut names = Vec::new();
        let mut k = j + 1;
        while k < close {
            let from = k;
            while k < close && chars[k] != ',' {
                k += 1;
            }
            let raw: String = chars[from..k].iter().collect();
            let lead = raw.len() - raw.trim_start().len();
            let name = raw.trim();
            if !name.is_empty() {
                let s = from + raw[..lead].chars().count();
                names.push((name.to_owned(), s, s + name.chars().count()));
            }
            k += 1;
        }
        out.push(PackageCommand {
            start,
            end: close + 1,
            options,
            names,
        });
        i = close + 1;
    }
    out
}

/// Hints about the packages a line loads: obsolete ones, and input and
/// font encodings that are not needed. `tests`: the tests for the engine
/// that the line starts in, brought to its end.
fn package_hints(line: &Line, lua: bool, tests: &mut EngineTests, out: &mut Vec<Hint>) {
    let mut read = 0;
    for cmd in package_commands(line) {
        tests.read(line, read, cmd.start);
        read = cmd.end;
        let lua = lua && !tests.inside();
        // In \verb|…| or typewriter text: masked.
        if line.chars.get(cmd.start) != Some(&'\\') {
            continue;
        }
        let alone = cmd.names.len() == 1;
        for (name, s, e) in &cmd.names {
            if let Some(o) = OBSOLETE_PACKAGES.iter().find(|o| o.name == name) {
                let help = match o.lua_help {
                    Some(h) if lua => h,
                    _ => o.help,
                };
                let message = match o.message {
                    Some(m) => m.to_owned(),
                    None => format!("package {name} is obsolete, {} replaces it", o.new),
                };
                let hint = line.hint(*e, message, help).about("packages").span(*s, *e);
                out.push(match o.replace {
                    Replace::Name(new) => hint.fix(*s, *e, new),
                    Replace::Command(text) if alone && cmd.options.trim().is_empty() => {
                        hint.fix(cmd.start, cmd.end, text)
                    }
                    _ => hint,
                });
                continue;
            }
            let options: Vec<&str> = cmd.options.split(',').map(str::trim).collect();
            let unneeded = match name.as_str() {
                // The branch of another engine may need them.
                _ if tests.inside() => None,
                "inputenc" if options == ["utf8"] => Some((
                    "\\usepackage[utf8]{inputenc} is not needed",
                    "remove it: UTF-8 is LaTeX's default input encoding since 2018, and \
                     LuaLaTeX ignores inputenc",
                )),
                "fontenc" if lua && options.contains(&"T1") => Some((
                    "fontenc with T1 is for pdflatex's 8-bit fonts",
                    "remove it: fontspec sets the Unicode encoding TU, and under LuaLaTeX, \
                     T1 fonts lack the characters after U+00FF",
                )),
                _ => None,
            };
            if let Some((message, help)) = unneeded {
                let mut hint = line.hint(*e, message, help).about("packages").span(*s, *e);
                hint.minor = true;
                out.push(if alone && options.len() == 1 {
                    hint.fix(cmd.start, cmd.end, "")
                } else {
                    hint
                });
            }
        }
    }
    tests.read(line, read, line.code);
}

/// Hints about the text of the document.
fn text_hints(line: &Line, german: bool, latex: bool, out: &mut Vec<Hint>) {
    // Definitions may use the primitives on purpose.
    let defines = [
        "\\def",
        "\\newcommand",
        "\\renewcommand",
        "\\providecommand",
    ]
    .iter()
    .any(|d| find(line, d).is_some());
    let chars = &line.chars;
    let code = line.code;
    // A straight quote is reported once per line.
    let mut quoted = false;
    let mut i = 0;
    while i < code {
        let c = chars[i];
        let math = line.math[i];
        if line.at(i, "$$") && !line.escaped(i) {
            let hint = line
                .hint(
                    i + 2,
                    "`$$ … $$` is plain TeX: in LaTeX it gives wrong spacing",
                    "write display math as \\[ … \\] (or an equation environment)",
                )
                .about("commands");
            // Both ends on the line: the fix.
            let close = (i + 2..code).find(|&j| line.at(j, "$$") && !line.escaped(j));
            out.push(match close {
                Some(j) => {
                    hint.span(i, j + 2)
                        .fix(i, j + 2, format!("\\[{}\\]", line.raw(i + 2, j)))
                }
                None => hint.span(i, i + 2),
            });
            return;
        }
        if line.at(i, "\\begin{eqnarray") {
            out.push(
                line.hint(
                    i + 15,
                    "eqnarray puts too much space around the relation signs",
                    "use the align environment of amsmath: a &= b \\\\ c &= d",
                )
                .about("commands")
                .span(i, i + 15),
            );
            return;
        }
        if c == '\\' {
            let name: String = chars[i + 1..code]
                .iter()
                .take_while(|c| c.is_ascii_alphabetic())
                .collect();
            let end = i + 1 + name.len();
            let next = chars.get(end).copied();
            let modern = match name.as_str() {
                "bf" => Some(("\\textbf{…}", "\\bfseries")),
                "it" => Some(("\\textit{…}", "\\itshape")),
                "rm" => Some(("\\textrm{…}", "\\rmfamily")),
                "sf" => Some(("\\textsf{…}", "\\sffamily")),
                "tt" => Some(("\\texttt{…}", "\\ttfamily")),
                "sc" => Some(("\\textsc{…}", "\\scshape")),
                "sl" => Some(("\\textsl{…}", "\\slshape")),
                _ => None,
            };
            if let Some((cmd, decl)) = modern
                && !next.is_some_and(|c| c.is_ascii_alphabetic())
            {
                let mut hint = line
                    .hint(
                        end,
                        format!("\\{name} is an obsolete font command"),
                        format!(
                            "use {cmd}, or {decl} inside a group (they combine: bold italic works)"
                        ),
                    )
                    .about("commands")
                    .span(i, end);
                // {\bf text} on one line, in text, without another of these
                // commands inside (they do not combine): \textbf{text}.
                if !math
                    && i > 0
                    && chars[i - 1] == '{'
                    && next == Some(' ')
                    && let Some(close) = closing_brace(chars, end, code)
                {
                    let inner = line.raw(end + 1, close);
                    if !has_old_font_command(&inner) {
                        let command = cmd.trim_end_matches("{…}");
                        hint = hint.fix(i - 1, close + 1, format!("{command}{{{inner}}}"));
                    }
                }
                out.push(hint);
                i = end;
                continue;
            }
            // Plain TeX's fractions and centring.
            let plain = match name.as_str() {
                "over" if math => Some(
                    "write \\frac{…}{…}; amsmath warns about \\over, whose numerator is all \
                     that comes before it in the group",
                ),
                "choose" if math => {
                    Some("write \\binom{…}{…} of amsmath, which takes the two parts as arguments")
                }
                "atop" if math => Some(
                    "write \\genfrac{}{}{0pt}{}{…}{…} of amsmath, or \\substack{… \\\\ …} \
                     below a sum",
                ),
                "centerline" if !math => Some(
                    "write \\centering inside the group or environment, or use a center \
                     environment; \\centerline does not work with color and misplaces text \
                     in lists",
                ),
                _ => None,
            };
            if let Some(help) = plain
                && latex
                && !defines
            {
                out.push(
                    line.hint(end, format!("\\{name} is a plain TeX command"), help)
                        .about("commands")
                        .span(i, end),
                );
                i = end;
                continue;
            }
            // \LaTeX is: the space after a command word is skipped.
            if matches!(
                name.as_str(),
                "LaTeX" | "TeX" | "LaTeXe" | "today" | "ldots" | "dots" | "ie" | "eg"
            ) && !math
                && next == Some(' ')
                && chars.get(end + 1).is_some_and(|c| c.is_alphanumeric())
            {
                out.push(
                    line.hint(
                        end,
                        format!("the space after \\{name} is swallowed"),
                        format!("write \\{name}{{}} followed by the space (or `\\{name}\\ `)"),
                    )
                    .span(i, end)
                    .fix(end, end, "{}"),
                );
            }
            if name == "ref" || name == "eqref" {
                // Figure \ref{x}: a line may break before the number.
                if i >= 2
                    && chars[i - 1] == ' '
                    && chars[i - 2].is_alphabetic()
                    && !line.escaped(i - 2)
                {
                    let word: String = chars[..i - 1]
                        .iter()
                        .rev()
                        .take_while(|c| c.is_alphabetic() || **c == '.')
                        .collect::<Vec<_>>()
                        .into_iter()
                        .rev()
                        .collect();
                    if REFERENCE_WORDS.contains(&word.as_str()) {
                        let start = i - 1 - word.chars().count();
                        out.push(
                            line.hint(
                                i,
                                format!("a line can break between `{word}` and the \\{name}"),
                                format!("tie them: {word}~\\{name}{{…}}"),
                            )
                            .span(start, end)
                            .fix(i - 1, i, "~"),
                        );
                    }
                }
            }
            i = end.max(i + 2);
            continue;
        }
        if math {
            // x^10, a_ij: only the first character is the script.
            if (c == '^' || c == '_') && !line.escaped(i) {
                let run: String = chars[i + 1..code]
                    .iter()
                    .take_while(|c| c.is_ascii_alphanumeric())
                    .collect();
                if run.chars().count() >= 2
                    && (run.chars().all(|c| c.is_ascii_digit())
                        || run.chars().all(|c| c.is_ascii_lowercase()))
                    && run.chars().count() <= 4
                {
                    let first = run.chars().next().unwrap_or(' ');
                    let rest: String = run.chars().skip(1).collect();
                    let end = i + 1 + run.chars().count();
                    out.push(
                        line.hint(
                            end,
                            format!(
                                "`{c}{run}` sets only `{first}` as the {}",
                                if c == '^' { "superscript" } else { "subscript" }
                            ),
                            format!(
                                "brace it: {c}{{{run}}} (as typed, it means {c}{{{first}}}{rest})"
                            ),
                        )
                        .about("structure")
                        .span(i, end)
                        .fix(i + 1, end, format!("{{{run}}}")),
                    );
                }
            }
            // sin(x) in math: italic letters.
            if c.is_ascii_lowercase()
                && (i == 0 || !chars[i - 1].is_ascii_alphabetic())
                && !line.escaped(i)
            {
                let word: String = chars[i..code]
                    .iter()
                    .take_while(|c| c.is_ascii_alphabetic())
                    .collect();
                if MATH_FUNCTIONS.contains(&word.as_str())
                    && chars
                        .get(i + word.len())
                        .is_some_and(|c| matches!(c, '(' | ' ' | '_' | '^' | '{'))
                {
                    out.push(
                        line.hint(
                            i + word.len(),
                            format!("`{word}` in math is set as the italic letters {}", word.chars().map(|c| c.to_string()).collect::<Vec<_>>().join(" ")),
                            format!("write \\{word} (for other names: \\operatorname{{…}} or \\DeclareMathOperator)"),
                        )
                        .span(i, i + word.len())
                        .fix(i, i, "\\"),
                    );
                }
            }
            i += 1;
            continue;
        }
        // Text.
        if c == '"' && !german && !line.escaped(i) {
            let prev = if i > 0 { chars[i - 1] } else { ' ' };
            if (prev == ' ' || prev == '(' || i == 0)
                && chars.get(i + 1).is_some_and(|c| c.is_alphanumeric())
            {
                if !quoted {
                    let hint = line.hint(
                        i + 1,
                        "straight double quote in text",
                        "write ``quoted'' (two backquotes, two apostrophes), or \\enquote{quoted} with csquotes",
                    );
                    // The closing quote on the line: the fix.
                    let close = (i + 2..code).find(|&j| {
                        chars[j] == '"'
                            && !chars[j - 1].is_whitespace()
                            && !line.escaped(j)
                            && !chars.get(j + 1).is_some_and(|c| c.is_alphanumeric())
                    });
                    out.push(match close {
                        Some(j) => {
                            hint.span(i, j + 1)
                                .fix(i, j + 1, format!("``{}''", line.raw(i + 1, j)))
                        }
                        None => hint.span(i, i + 1),
                    });
                }
                quoted = true;
            }
        }
        if line.at(i, "...")
            && (i == 0 || !matches!(chars[i - 1], '.' | ','))
            && !matches!(chars.get(i + 3), Some('.' | ','))
        {
            // \dots swallows the space after it, and takes the letters
            // after it as part of its name.
            let glued = chars
                .get(i + 3)
                .is_some_and(|c| c.is_alphabetic() || *c == ' ');
            out.push(
                line.hint(
                    i + 3,
                    "three periods instead of an ellipsis",
                    "write \\dots",
                )
                .span(i, i + 3)
                .fix(i, i + 3, if glued { "\\dots{}" } else { "\\dots" }),
            );
            i += 3;
            continue;
        }
        if (line.at(i, "e.g. ") || line.at(i, "i.e. ")) && (i == 0 || !chars[i - 1].is_alphabetic())
        {
            let abbr: String = chars[i..i + 4].iter().collect();
            out.push(
                line.hint(
                    i + 4,
                    format!("TeX puts a sentence space after the period of `{abbr}`"),
                    format!("write {abbr}\\ or {abbr}, (with a comma)"),
                )
                .span(i, i + 4)
                .fix(i + 4, i + 5, "\\ "),
            );
            i += 4;
            continue;
        }
        // 10-20: a range wants an en dash.
        if c == '-'
            && i > 0
            && chars[i - 1].is_ascii_digit()
            && chars.get(i + 1).is_some_and(|c| c.is_ascii_digit())
            && (i < 2 || chars[i - 2].is_ascii_digit() || chars[i - 2] == ' ')
        {
            let before: String = chars[..i]
                .iter()
                .rev()
                .take_while(|c| c.is_ascii_digit())
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
                .collect();
            let after: String = chars[i + 1..code]
                .iter()
                .take_while(|c| c.is_ascii_digit())
                .collect();
            let prefix = chars[..i - before.len()].iter().rev().find(|c| **c != ' ');
            let just_before = (i - before.len()).checked_sub(1).map(|k| chars[k]);
            let just_after = chars.get(i + 1 + after.len()).copied();
            // Not dates (2024-10-18), phone numbers or identifiers.
            if before.len() <= 4
                && after.len() <= 4
                && just_after != Some('-')
                && prefix != Some(&'-')
                && !just_before.is_some_and(|c| c.is_alphanumeric() || "[{=/:#".contains(c))
                && !just_after.is_some_and(|c| c.is_alphanumeric() || c == ']')
            {
                out.push(
                    line.hint(
                        i + 1,
                        format!("`{before}-{after}` uses a hyphen for a range"),
                        format!("use an en dash for ranges: {before}--{after}"),
                    )
                    .span(i - before.len(), i + 1 + after.len())
                    .fix(i, i + 1, "--"),
                );
            }
        }
        // Section 3, Figure 2: numbers that \ref would keep right.
        for word in [
            "Section ",
            "Figure ",
            "Table ",
            "Chapter ",
            "Equation ",
            "Fig. ",
            "Eq. ",
        ] {
            if line.at(i, word)
                && (i == 0 || !chars[i - 1].is_alphabetic())
                && chars
                    .get(i + word.len())
                    .is_some_and(|c| c.is_ascii_digit())
            {
                let num: String = chars[i + word.len()..code]
                    .iter()
                    .take_while(|c| c.is_ascii_digit() || **c == '.')
                    .collect();
                let num = num.trim_end_matches('.');
                let end = i + word.len() + num.len();
                out.push(
                    line.hint(
                        end,
                        format!("hard-coded number in `{}{num}`", word),
                        "give the target a \\label{…} and write \\ref{…} (or \\cref{…}): numbers then stay right when the document changes",
                    )
                    .about("references").span(i, end),
                );
            }
        }
        i += 1;
    }
    // Float placement [h] alone.
    for env in ["figure", "table"] {
        if let Some(end) = find(line, &format!("\\begin{{{env}}}[h]")) {
            out.push(
                line.hint(
                    end,
                    format!("[h] alone often sends the {env} to the end of the chapter"),
                    "allow other placements: [htbp]",
                )
                .about("layout")
                .span(end - 3, end)
                .fix(end - 2, end - 1, "htbp"),
            );
        }
    }
}

/// The offset of the `}` closing the group open before `from`, on the line.
fn closing_brace(chars: &[char], from: usize, code: usize) -> Option<usize> {
    let mut depth = 0usize;
    let mut j = from;
    while j < code {
        match chars[j] {
            '\\' => j += 1,
            '{' => depth += 1,
            '}' if depth == 0 => return Some(j),
            '}' => depth -= 1,
            _ => {}
        }
        j += 1;
    }
    None
}

/// Whether `text` contains one of the obsolete font commands (`\bf`, …).
fn has_old_font_command(text: &str) -> bool {
    let chars: Vec<char> = text.chars().collect();
    (0..chars.len()).any(|i| {
        chars[i] == '\\' && {
            let name: String = chars[i + 1..]
                .iter()
                .take_while(|c| c.is_ascii_alphabetic())
                .collect();
            matches!(
                name.as_str(),
                "bf" | "it" | "rm" | "sf" | "tt" | "sc" | "sl"
            )
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn messages(text: &str) -> Vec<String> {
        let mut out = Vec::new();
        file_hints_into("./t.tex", text, false, &[], &mut out);
        out.into_iter().map(|h| h.message).collect()
    }

    #[test]
    fn hints_only_for_document_sources() {
        // A .bib file has its own hints, not those of the text.
        let bib = "@misc{k,\n  title = {A \"quoted\" title...},\n  author = {A. Author and B. Author},\n}\n";
        assert!(file_hints("refs.bib", bib, false, &[]).is_empty());
        assert!(file_hints("file:///p/refs.BIB", bib, false, &[]).is_empty());
        assert_eq!(
            file_hints("refs.bib", "@misc{k, month = {May}}\n", false, &[])[0].message,
            "the month `{May}` as text"
        );
        assert_eq!(
            bib_files("\\bibliography{a, b.bib}\\addbibresource{c.bib} % \\bibliography{d}"),
            ["a.bib", "b.bib", "c.bib"]
        );
        assert!(uses_biblatex("\\usepackage[style=apa]{biblatex}"));
        for other in ["macros.sty", "x.cls", "code.lua", "data.csv", ".latexmkrc"] {
            assert!(
                file_hints(other, "Say \"so\"...\n", false, &[]).is_empty(),
                "{other}"
            );
        }
        for tex in ["ch.tex", "file:///p/ch.TEX", "ch.ltx", "chapters/intro"] {
            assert!(
                !file_hints(tex, "Say \"so\".\n", false, &[]).is_empty(),
                "{tex}"
            );
        }
    }

    #[test]
    fn verbatim_environments_of_the_project() {
        let sty = "\\DefineVerbatimEnvironment{terminal}{Verbatim}{}\n\
                   \\newenvironment{shell}\n  {\\VerbatimEnvironment\\begin{terminal}}\n  {\\end{terminal}}\n\
                   \\newtcblisting{code}{}\n\\lstnewenvironment{py}{}{}\n\
                   \\newenvironment{box}{\\begin{center}}{\\end{center}}\n";
        assert_eq!(
            verbatim_environments(sty),
            ["terminal", "code", "py", "shell"]
        );
        let text = "\\begin{shell}\n$ ln -s \"a\" b...\n\\end{shell}\nWait...\n";
        let mut out = Vec::new();
        file_hints_into(
            "./t.tex",
            text,
            false,
            &verbatim_environments(sty),
            &mut out,
        );
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].line, 4);
        assert_eq!(
            local_packages("\\usepackage[x]{a, b}\\RequirePackage{c}% \\usepackage{d}\n"),
            ["a", "b", "c"]
        );
    }

    #[test]
    fn nothing_after_end_document() {
        let main = |text: &str| {
            let mut out = Vec::new();
            file_hints_into("./t.tex", text, true, &[], &mut out);
            out.into_iter().map(|h| h.message).collect::<Vec<_>>()
        };
        let doc = "\\documentclass{article}\n\\usepackage{hyperref}\n\\begin{document}\nFoo.\n\\end{document}\n";
        assert!(main(doc).is_empty());
        // Notes kept after \end{document} are not read by TeX.
        let notes = "\\usepackage{amsmath}\n\\usepackage{xcolor}\n$$x$$\n";
        assert!(main(&format!("{doc}{notes}")).is_empty());
        let before = doc.replace("\\begin{document}", &format!("{notes}\\begin{{document}}"));
        assert!(
            main(&before)
                .iter()
                .any(|m| m.contains("hyperref is loaded before 2"))
        );
    }

    #[test]
    fn package_order_hints_mark_the_name() {
        let doc = "\\usepackage{cleveref}\n\\PassOptionsToPackage{x}{hyperref}\
                   \\usepackage[colorlinks]{ amsmath, hyperref }\n\\usepackage{a}\n\
                   \\usepackage{b}\n\\begin{document}\n\\end{document}\n";
        let mut out = Vec::new();
        file_hints_into("./t.tex", doc, true, &[], &mut out);
        let marked: Vec<(u32, String)> = out
            .iter()
            .map(|h| {
                let (s, e) = h.span.expect("a span");
                assert_eq!(h.column, e);
                let line = doc.lines().nth(h.line as usize - 1).unwrap();
                (h.line, line.chars().skip(s).take(e - s).collect())
            })
            .collect();
        assert_eq!(
            marked,
            [(1, "cleveref".to_owned()), (2, "hyperref".to_owned())]
        );
        assert!(out[1].message.contains("before 2"));
        // In a float, the whole \label.
        let float = "\\begin{figure}\n\\label{fig:é}\\caption{C}\n\\end{figure}\n";
        let h = &file_hints("./t.tex", float, false, &[])[0];
        let line = float.lines().nth(1).unwrap();
        let (s, e) = h.span.unwrap();
        assert_eq!(
            line.chars().skip(s).take(e - s).collect::<String>(),
            "\\label{fig:é}"
        );
    }

    /// The hints of `text` as a main file (with a preamble).
    fn main_messages(text: &str) -> Vec<String> {
        let mut out = Vec::new();
        file_hints_into("./t.tex", text, true, &[], &mut out);
        out.into_iter().map(|h| h.message).collect()
    }

    /// `text` with the fix of its hint `message` applied, if it has one.
    fn moved(text: &str, message: &str) -> Option<String> {
        let mut out = Vec::new();
        file_hints_into("./t.tex", text, true, &[], &mut out);
        let h = out.iter().find(|h| h.message.contains(message))?;
        let f = h.fix.as_ref()?;
        let last = h.fix_end_line.unwrap_or(h.line) as usize;
        let nl = if text.contains("\r\n") { "\r\n" } else { "\n" };
        let lines: Vec<&str> = text.split(nl).collect();
        let first = h.line as usize;
        let head: String = lines[first - 1].chars().take(f.start).collect();
        let tail: String = lines[last - 1].chars().skip(f.end).collect();
        let mut new = lines[..first - 1].to_vec();
        let middle = format!("{head}{}{tail}", f.replacement);
        new.push(&middle);
        new.extend(&lines[last..]);
        Some(new.join(nl))
    }

    #[test]
    fn moving_hyperref_last() {
        let end = "\\begin{document}\n\\end{document}\n";
        // Options, a comment, cleveref that follows it, and a package
        // that should come after cleveref too.
        let doc = format!(
            "\\documentclass{{article}}\n\\usepackage[colorlinks]{{hyperref}} % links\n\
             \\usepackage{{cleveref}}\n\\usepackage{{a}}\n  \\usepackage{{b}}\\newcommand\\x{{}}\n\
             \\usepackage{{bookmark}}\n{end}"
        );
        let fixed = moved(&doc, "hyperref is loaded before").unwrap();
        assert_eq!(
            fixed,
            format!(
                "\\documentclass{{article}}\n\\usepackage{{a}}\n  \\usepackage{{b}}\\newcommand\\x{{}}\n  \
                 \\usepackage[colorlinks]{{hyperref}} % links\n  \\usepackage{{cleveref}}\n\
                 \\usepackage{{bookmark}}\n{end}"
            )
        );
        assert!(main_messages(&doc).len() == 1);
        assert!(
            main_messages(&fixed).is_empty(),
            "{:?}",
            main_messages(&fixed)
        );
        // In a list, with the list's options and a date.
        let doc = format!(
            "\\usepackage[x]{{amsmath, hyperref,graphicx}}[2020/01/01]% c\n\\usepackage{{c}}\n{end}"
        );
        assert_eq!(
            moved(&doc, "hyperref is loaded before").unwrap(),
            format!(
                "\\usepackage[x]{{amsmath,graphicx}}[2020/01/01]% c\n\\usepackage{{c}}\n\
                 \\usepackage[x]{{hyperref}}\n{end}"
            )
        );
        let doc = format!("\\usepackage{{hyperref , a}}\n\\usepackage{{b}}\n{end}");
        assert_eq!(
            moved(&doc, "hyperref is loaded before").unwrap(),
            format!("\\usepackage{{a}}\n\\usepackage{{b}}\n\\usepackage{{hyperref}}\n{end}")
        );
        // Windows line ends.
        let doc =
            "\\usepackage{hyperref}\r\n\\usepackage{a}\r\n\\usepackage{b}\r\n\\begin{document}\r\n";
        assert_eq!(
            moved(doc, "hyperref is loaded before").unwrap(),
            "\\usepackage{a}\r\n\\usepackage{b}\r\n\\usepackage{hyperref}\r\n\\begin{document}\r\n"
        );
        // Two neighbours in a list: no fix.
        let doc = format!("\\usepackage{{hyperref, cleveref, a}}\n\\usepackage{{b}}\n{end}");
        assert!(moved(&doc, "hyperref is loaded before").is_none());
        let mut out = Vec::new();
        file_hints_into("./t.tex", &doc, true, &[], &mut out);
        assert!(out[0].message.contains("hyperref is loaded") && out[0].fix.is_none());
    }

    #[test]
    fn moving_cleveref_after_hyperref() {
        let doc = "\\usepackage{cleveref}\n\\usepackage{a}\n\\usepackage[hidelinks]{hyperref}\n\
                   \\begin{document}\n";
        let fixed = moved(doc, "cleveref is loaded before").unwrap();
        assert_eq!(
            fixed,
            "\\usepackage{a}\n\\usepackage[hidelinks]{hyperref}\n\\usepackage{cleveref}\n\
             \\begin{document}\n"
        );
        assert_eq!(main_messages(doc), ["cleveref is loaded before hyperref"]);
        assert!(main_messages(&fixed).is_empty());
        // Not in the terminal's diagnostic: it has fixes of one line only.
        let mut out = Vec::new();
        file_hints_into("./t.tex", doc, true, &[], &mut out);
        assert!(out[0].diagnostic().fixes.is_empty());
    }

    #[test]
    fn display_math_and_old_commands() {
        assert_eq!(messages("$$x$$\n").len(), 1);
        assert!(messages("{\\bf x}\n")[0].contains("\\bf"));
        assert!(messages("\\bfseries x\n").is_empty());
    }

    #[test]
    fn scripts_and_functions() {
        let m = messages("$x^10 + \\sin x + sin(x)$\n");
        assert!(m.iter().any(|m| m.contains("`^10`")), "{m:?}");
        assert!(m.iter().any(|m| m.contains("`sin`")), "{m:?}");
        assert_eq!(m.len(), 2, "{m:?}");
        assert!(messages("x^10 in text is not math\n").is_empty());
        // A dollar sign in \verb opens no math, on its line or after it.
        assert!(messages("apply \\verb|change.case$| to\n\\cs{q_no_value}\n").is_empty());
        assert_eq!(messages("\\verb*!$! then $x^10$\n").len(), 1);
    }

    #[test]
    fn text_hints() {
        assert_eq!(messages("He said \"hello\".\n").len(), 1);
        // Typewriter text means its straight quotes.
        assert!(messages("lines \\texttt{key = \"value\"} and\n").is_empty());
        assert!(messages("{\\ttfamily key = \"value\"} and\n").is_empty());
        assert!(messages("\\lstinline|key = \"value\"| and\n").is_empty());
        assert_eq!(messages("{\\ttfamily x} then \"y\" z\n").len(), 1);
        assert_eq!(messages("Wait...\n").len(), 1);
        assert_eq!(messages("See Figure \\ref{f}.\n").len(), 1);
        assert!(messages("See Figure~\\ref{f}.\n").is_empty());
        assert_eq!(messages("pages 10-20\n").len(), 1);
        assert!(messages("on 2024-10-18\n").is_empty());
        assert_eq!(messages("as in Section 3.2 above\n").len(), 1);
        assert!(messages("% Section 3 in a comment\n").is_empty());
        assert_eq!(messages("\\LaTeX is fine\n").len(), 1);
    }

    /// The line `text` with the fix of its only hint applied.
    fn fixed(text: &str) -> String {
        let mut out = Vec::new();
        file_hints_into("./t.tex", text, false, &[], &mut out);
        assert_eq!(out.len(), 1, "{text}");
        let fix = out[0].fix.as_ref().expect("a fix");
        let chars: Vec<char> = text.chars().collect();
        let head: String = chars[..fix.start].iter().collect();
        let tail: String = chars[fix.end..].iter().collect();
        format!("{head}{}{tail}", fix.replacement)
    }

    #[test]
    fn fixes() {
        assert_eq!(fixed("Wait... then"), "Wait\\dots{} then");
        assert_eq!(fixed("and so on..."), "and so on\\dots");
        assert_eq!(fixed("a $$x+y$$ b"), "a \\[x+y\\] b");
        assert_eq!(fixed("a {\\bf bold} b"), "a \\textbf{bold} b");
        assert_eq!(fixed("$x^10$"), "$x^{10}$");
        assert_eq!(fixed("$sin(x)$"), "$\\sin(x)$");
        assert_eq!(fixed("He said \"hello\"."), "He said ``hello''.");
        assert_eq!(fixed("See Figure \\ref{f}."), "See Figure~\\ref{f}.");
        assert_eq!(fixed("pages 10-20"), "pages 10--20");
        assert_eq!(fixed("as e.g. here"), "as e.g.\\ here");
        assert_eq!(fixed("\\LaTeX is"), "\\LaTeX{} is");
        assert_eq!(fixed("\\begin{figure}[h]"), "\\begin{figure}[htbp]");
        // No fix where it would change the meaning.
        let mut out = Vec::new();
        file_hints_into("./t.tex", "{\\bf x \\it y}\n\\bf z\n", false, &[], &mut out);
        assert!(out.iter().all(|h| h.fix.is_none()));
    }

    #[test]
    fn obsolete_packages() {
        let hints = |text: &str| {
            let mut out = Vec::new();
            file_hints_into("./t.tex", text, false, &[], &mut out);
            out
        };
        let m = messages("\\usepackage{subfigure}\n\\usepackage[cm]{fullpage}% a4wide\n");
        assert_eq!(
            m,
            [
                "package subfigure is obsolete, subcaption replaces it",
                "package fullpage sets fixed margins, geometry sets them for any paper"
            ]
        );
        // One hint per package of a list, at its name.
        let h = hints("\\usepackage{amsmath, epsfig,times}\n");
        assert_eq!(h.len(), 2);
        assert_eq!((h[0].span, h[1].span), (Some((21, 27)), Some((28, 33))));
        assert!(h[1].help.contains("newtxtext") && h[1].help.contains("TeX Gyre Termes"));
        assert!(h.iter().all(|h| h.fix.is_none()));
        // Written for LuaLaTeX: only the fontspec way.
        let h = hints("\\usepackage{fontspec}\n\\usepackage{palatino}\n");
        assert!(h[0].help.starts_with("palatino sets the text fonts only"));
        assert!(!h[0].help.contains("newpx"));
        assert!(messages("\\usepackage{fancyhdr,subcaption}\n% \\usepackage{subfig}\n").is_empty());
        assert!(messages("\\usepackagex{subfig}\n\\RequirePackage{caption2}\n").len() == 1);
        // Quoted, not loaded.
        assert!(messages("Not \\verb|\\usepackage[utf8]{inputenc}|.\n").is_empty());
    }

    #[test]
    fn obsolete_package_fixes() {
        assert_eq!(
            fixed("\\usepackage[myheadings]{fancyheadings}"),
            "\\usepackage[myheadings]{fancyhdr}"
        );
        assert_eq!(
            fixed("\\usepackage{t1enc} % fonts"),
            "\\usepackage[T1]{fontenc} % fonts"
        );
        // t1enc with others in the list: no fix.
        let mut out = Vec::new();
        file_hints_into(
            "./t.tex",
            "\\usepackage{t1enc,amsmath}\n",
            false,
            &[],
            &mut out,
        );
        assert!(out[0].fix.is_none());
        assert_eq!(fixed("\\usepackage[utf8]{inputenc}"), "");
        // \usepackage[T1]{fontenc} is right for pdflatex.
        assert!(messages("\\usepackage[T1]{fontenc}\n").is_empty());
        let lua = "\\usepackage[T1]{fontenc}\n\\usepackage{fontspec}\n";
        let mut out = Vec::new();
        file_hints_into("./t.tex", lua, false, &[], &mut out);
        assert_eq!(out.len(), 1);
        assert!(out[0].minor && out[0].fix.is_some());
        assert_eq!(
            out[0].message,
            "fontenc with T1 is for pdflatex's 8-bit fonts"
        );
        assert!(messages("\\usepackage[latin1]{inputenc}\n").is_empty());
    }

    #[test]
    fn plain_tex_commands() {
        let m = messages("$a \\over b$, ${n \\choose k}$ and $\\overline{x}$\n");
        assert_eq!(
            m,
            [
                "\\over is a plain TeX command",
                "\\choose is a plain TeX command"
            ]
        );
        assert_eq!(messages("\\centerline{A title}\n").len(), 1);
        assert!(messages("\\newcommand\\half{{1\\over 2}}\n").is_empty());
        assert!(messages("\\over in text is not math\n").is_empty());
        // A plain TeX document.
        let plain = "$a \\over b$\n\\centerline{x}\n\\bye\n";
        let mut out = Vec::new();
        file_hints_into("./t.tex", plain, true, &[], &mut out);
        assert!(out.is_empty());
    }

    #[test]
    fn verbatim_is_skipped() {
        assert!(messages("\\begin{verbatim}\n$$ x...\n\\end{verbatim}\n").is_empty());
    }

    /// Issue #123: `\begin {lstlisting}`, with a space.
    #[test]
    fn verbatim_with_a_space_before_its_name() {
        let doc = "\\documentclass {article}\n    \\usepackage{listings}\n\\begin {document}\n\
                   \\begin {lstlisting}\nif (...) {\n    ...\n}\n\\end{lstlisting}\n\
                   Wait...\n\\end {document}\nNot read...\n";
        let mut out = Vec::new();
        file_hints_into("./t.tex", doc, true, &[], &mut out);
        assert_eq!(out.iter().map(|h| h.line).collect::<Vec<_>>(), [9]);
        assert_eq!(
            messages("\\begin {lstlisting}\n...\n\\end {lstlisting}\nWait...\n").len(),
            1
        );
        assert_eq!(package_insertion(doc, "xcolor"), Some(2));
    }

    #[test]
    fn packages_over_several_lines() {
        let text = "\\documentclass{article}\n\\usepackage[\n  backend=biber, % the default\n  \
                    style=numeric\n]{biblatex}\n\\usepackage{a,\n  b}[2020/01/01]\n\
                    % \\usepackage{c}\n\\usepackagex{d}\n";
        let loads = package_loads(text);
        let names: Vec<(&str, u32)> = loads
            .iter()
            .map(|p| (p.name.as_str(), p.end_line))
            .collect();
        assert_eq!(names, [("biblatex", 5), ("a", 7), ("b", 7)]);
        assert_eq!(loads[0].options, "\n  backend=biber, \n  style=numeric\n");
        assert!(uses_biblatex(text));
    }

    #[test]
    fn where_a_package_goes() {
        let doc = "% a comment\n\\documentclass[\n  a4paper\n]{article}\n\\usepackage{amsmath}\n\
                   \\usepackage[\n  colorlinks\n]{hyperref}\n\\newcommand\\x{}\n\\begin{document}\n\
                   \\usepackage{late}\n\\end{document}\n";
        // Before hyperref, except for those that follow it.
        assert_eq!(package_insertion(doc, "xcolor"), Some(5));
        assert_eq!(package_insertion(doc, "cleveref"), Some(8));
        assert_eq!(package_insertion(doc, "amsmath"), None);
        let bare = "\\documentclass[\n  a4paper\n]{article}\n\\begin{document}\n\\end{document}\n";
        assert_eq!(package_insertion(bare, "xcolor"), Some(3));
        assert_eq!(package_insertion("\\begin{document}\n", "xcolor"), None);
        assert_eq!(
            package_insertion("\\input{preamble}\nText.\n", "xcolor"),
            None
        );
    }

    #[test]
    fn case_of_titles() {
        let case = |t: &str| title_case(&[t]);
        // biblatex's standard styles keep titles as written.
        assert_eq!(
            case("\\usepackage[\n  backend=biber,\n  style=numeric\n]{biblatex}\n"),
            TitleCase::AsWritten
        );
        assert_eq!(
            case(
                "\\usepackage{biblatex}\n\
                 \\DeclareFieldFormat{titlecase}{\\MakeSentenceCase*{#1}}\n"
            ),
            TitleCase::Sentence
        );
        assert_eq!(
            case(
                "\\usepackage{biblatex}\n% \\DeclareFieldFormat{titlecase}{\\MakeSentenceCase*{#1}}\n"
            ),
            TitleCase::AsWritten
        );
        assert_eq!(
            case("\\usepackage[style=ieee]{biblatex}\n"),
            TitleCase::Sentence
        );
        assert_eq!(
            case("\\usepackage{biblatex-chicago}\n"),
            TitleCase::Sentence
        );
        // BibTeX.
        assert_eq!(
            case("\\bibliographystyle{plain}\n\\bibliography{refs}\n"),
            TitleCase::Sentence
        );
        assert_eq!(case("Text.\n"), TitleCase::Unknown);
        // The case of titles over the project's files.
        assert_eq!(
            title_case(&["\\input{preamble}\n", "\\usepackage{biblatex}\n"]),
            TitleCase::AsWritten
        );
    }

    #[test]
    fn project_hints_rank_casing_last() {
        let dir = std::env::temp_dir().join(format!("retex-lint-case-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let bib = "@misc{a, title = {On DNA}}\n@misc{b, doi = {https://doi.org/10.1/x}}\n";
        std::fs::write(dir.join("refs.bib"), bib).unwrap();
        let messages = |main: &str, case| {
            std::fs::write(dir.join("main.tex"), main).unwrap();
            hints_with(&dir, "main.tex", case)
                .into_iter()
                .map(|h| h.message)
                .collect::<Vec<_>>()
        };
        let bibtex = "\\documentclass{article}\n\\begin{document}\n\\bibliography{refs}\n\
                      \\end{document}\n";
        assert_eq!(
            messages(bibtex, None),
            [
                "the DOI is given as `https://doi.org/`",
                "`DNA` in a title may be lowercased"
            ]
        );
        // What the build found out wins over the source.
        assert_eq!(
            messages(bibtex, Some(TitleCase::AsWritten)),
            ["the DOI is given as `https://doi.org/`"]
        );
        let biblatex = "\\documentclass{article}\n\\usepackage[\n  style=numeric\n]{biblatex}\n\
                        \\addbibresource{refs.bib}\n\\begin{document}\n\\end{document}\n";
        assert_eq!(
            messages(biblatex, None),
            ["the DOI is given as `https://doi.org/`"]
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn files_named_after_a_percent_sign() {
        assert_eq!(included_files("50\\% \\input{a} % \\input{b}"), ["a"]);
        assert_eq!(
            bib_files("50\\% \\bibliography{a} % \\bibliography{b}"),
            ["a.bib"]
        );
    }
}
