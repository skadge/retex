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

use std::path::Path;

use retex_diag::{Diagnostic, Fix, Severity};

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
        d.fixes = self.fix.iter().cloned().collect();
        d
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
    let mut files = vec![main.to_owned()];
    let mut seen = Vec::new();
    let mut sources = Vec::new();
    let mut verbatim = Vec::new();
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
        for package in local_packages(&text) {
            if let Ok(bytes) = std::fs::read(root.join(format!("{package}.sty"))) {
                verbatim.extend(verbatim_environments(&String::from_utf8_lossy(&bytes)));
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
    let biblatex = sources.iter().any(|(_, t, _)| uses_biblatex(t));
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
                !biblatex,
            ));
        }
    }
    out
}

/// The packages `\usepackage` loads (`a`, `b` of `\usepackage[x]{a,b}`):
/// those of the project are read for its verbatim environments.
pub fn local_packages(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for l in text.lines() {
        let code = l.split('%').next().unwrap_or("");
        for cmd in ["\\usepackage", "\\RequirePackage"] {
            let mut rest = code;
            while let Some(i) = rest.find(cmd) {
                rest = &rest[i + cmd.len()..];
                let r = rest.trim_start();
                let r = if r.starts_with('[') {
                    r.split_once(']').map_or("", |(_, x)| x)
                } else {
                    r
                };
                if let Some(names) = r
                    .trim_start()
                    .strip_prefix('{')
                    .and_then(|r| r.split_once('}'))
                {
                    out.extend(
                        names
                            .0
                            .split(',')
                            .map(|n| n.trim().to_owned())
                            .filter(|n| !n.is_empty()),
                    );
                }
            }
        }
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
        let code = l.split('%').next().unwrap_or("");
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
    project_hints(file, text, is_main, verbatim, false)
}

/// The hints of one file of a project ([`file_hints`]); `biblatex`: the
/// project uses biblatex, whose standard styles keep the case of titles,
/// so that a `.bib` file's titles need no braces.
pub fn project_hints(
    file: &str,
    text: &str,
    is_main: bool,
    verbatim: &[String],
    biblatex: bool,
) -> Vec<Hint> {
    let mut out = Vec::new();
    if is_bib(file) {
        return crate::bibhints::hints(file, text, !biblatex);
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

/// Whether `text` loads biblatex.
pub fn uses_biblatex(text: &str) -> bool {
    local_packages(text).iter().any(|p| p == "biblatex")
}

/// The `.bib` files `text` names (`\bibliography{a,b}`,
/// `\addbibresource{x.bib}`), with their extension.
pub fn bib_files(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for l in text.lines() {
        let code = l.split('%').next().unwrap_or("");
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
    let mut in_math_env = 0usize;
    let mut verbatim: Option<String> = None;
    let mut in_document = !is_main || !text.contains("\\begin{document}");
    let mut inline = false;
    // In a figure or table: whether its \caption was seen, and a \label
    // seen before it.
    let mut in_float = false;
    let mut float_caption = false;
    let mut float_label: Option<Hint> = None;
    let mut packages: Vec<(String, u32)> = Vec::new();
    // TeX reads nothing after \end{document} in the main file.
    let mut ended = false;
    for (n, raw) in text.lines().enumerate() {
        if ended {
            break;
        }
        let number = n as u32 + 1;
        if let Some(end) = &verbatim {
            if raw.contains(end.as_str()) {
                verbatim = None;
            }
            continue;
        }
        let chars: Vec<char> = raw.chars().collect();
        let code = comment_start(&chars);
        // Math mode of each character (roughly).
        let mut math = vec![false; chars.len()];
        let mut i = 0;
        while i < code {
            let rest = &chars[i..code];
            let starts = |s: &str| rest.iter().copied().take(s.chars().count()).eq(s.chars());
            if starts("\\begin{") || starts("\\end{") {
                let begin = starts("\\begin{");
                let skip = if begin { 7 } else { 5 };
                let name: String = rest[skip..].iter().take_while(|&&c| c != '}').collect();
                if begin
                    && (VERBATIM_ENVIRONMENTS.contains(&name.as_str()) || defined.contains(&name))
                {
                    verbatim = Some(format!("\\end{{{name}}}"));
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
        if !in_document {
            preamble_hints(&line, &mut packages, out);
            continue;
        }
        text_hints(&line, german, out);
        // \label before \caption in a float: \ref then gives the section's
        // number.
        if in_float {
            let label = find(&line, "\\label{");
            let caption = find(&line, "\\caption");
            if let Some(end) = label
                && !float_caption
                && caption.is_none_or(|c| c > end)
            {
                float_label = Some(line.hint(
                    end,
                    "\\label before \\caption: \\ref gives the section number, not the figure's",
                    "put \\label after (or inside) \\caption",
                ));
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

/// The index of the first `%` that starts a comment.
fn comment_start(chars: &[char]) -> usize {
    let mut i = 0;
    while i < chars.len() {
        match chars[i] {
            '\\' => i += 2,
            '%' => return i,
            _ => i += 1,
        }
    }
    chars.len()
}

/// The character offset after the first `s` in the code of `line`.
fn find(line: &Line, s: &str) -> Option<usize> {
    (0..line.code)
        .find(|&i| line.at(i, s))
        .map(|i| i + s.chars().count())
}

/// Hints about the preamble: package order.
fn preamble_hints(line: &Line, packages: &mut Vec<(String, u32)>, _: &mut [Hint]) {
    // The unmasked text: package names are arguments.
    let code: String = line.text.chars().take(line.code).collect();
    let mut rest = code.as_str();
    while let Some(i) = rest.find("\\usepackage") {
        rest = &rest[i + "\\usepackage".len()..];
        let r = rest.trim_start();
        let r = if r.starts_with('[') {
            r.split_once(']').map_or("", |(_, x)| x)
        } else {
            r
        };
        if let Some((names, _)) = r.strip_prefix('{').and_then(|a| a.split_once('}')) {
            for name in names.split(',') {
                packages.push((name.trim().to_owned(), line.number));
            }
        }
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
fn hyperref_order(file: &str, text: &str, packages: &[(String, u32)], out: &mut Vec<Hint>) {
    let Some(h) = packages.iter().position(|(p, _)| p == "hyperref") else {
        return;
    };
    let line_text = |n: u32| text.lines().nth(n as usize - 1).unwrap_or("").to_owned();
    if let Some((_, l)) = packages[..h].iter().find(|(p, _)| p == "cleveref") {
        let src = line_text(*l);
        let col = src
            .find("cleveref")
            .map_or(0, |i| src[..i].chars().count() + 8);
        out.push(Hint {
            file: file.to_owned(),
            line: *l,
            source: src,
            column: col,
            message: "cleveref is loaded before hyperref".to_owned(),
            help: "load cleveref after hyperref, or its references are not links".to_owned(),
            span: None,
            fix: None,
        });
    }
    let later: Vec<&str> = packages[h + 1..]
        .iter()
        .map(|(p, _)| p.as_str())
        .filter(|p| !AFTER_HYPERREF.contains(p))
        .collect();
    if later.len() >= 2 {
        let (_, l) = &packages[h];
        let src = line_text(*l);
        let col = src
            .find("hyperref")
            .map_or(0, |i| src[..i].chars().count() + 8);
        out.push(Hint {
            file: file.to_owned(),
            line: *l,
            source: src,
            column: col,
            message: format!("hyperref is loaded before {} other packages", later.len()),
            help: "hyperref should be loaded last (except cleveref and a few others), as it \
                   changes commands of the packages loaded before it"
                .to_owned(),
            span: None,
            fix: None,
        });
    }
}

/// Hints about the text of the document.
fn text_hints(line: &Line, german: bool, out: &mut Vec<Hint>) {
    let chars = &line.chars;
    let code = line.code;
    // A straight quote is reported once per line.
    let mut quoted = false;
    let mut i = 0;
    while i < code {
        let c = chars[i];
        let math = line.math[i];
        if line.at(i, "$$") && !line.escaped(i) {
            let hint = line.hint(
                i + 2,
                "`$$ … $$` is plain TeX: in LaTeX it gives wrong spacing",
                "write display math as \\[ … \\] (or an equation environment)",
            );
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
                    .span(i, end),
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
    fn verbatim_is_skipped() {
        assert!(messages("\\begin{verbatim}\n$$ x...\n\\end{verbatim}\n").is_empty());
    }
}
