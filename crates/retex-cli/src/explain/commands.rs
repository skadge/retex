//! Undefined commands and unknown environments, and the packages that define
//! them.

use std::path::Path;

use super::entries::{index_format, is_generated};
use super::files::edit_distance;
use super::source::{find_after, find_line, line_of, locate, marked_cs};
use super::{Context, State, loaded, rewrite};
use retex_engine::diag::{Diagnostic, Fix};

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
pub(super) fn undefined_command(d: &mut Diagnostic, ctx: &Context, _: &mut State) -> bool {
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
    if index_format(d, ctx, &name) {
        return true;
    }
    if !in_document && let Some(file) = d.file.clone().filter(|f| is_generated(f)) {
        // The name comes from an entry of the document.
        let short = Path::new(&file)
            .file_name()
            .map_or_else(|| file.clone().into(), |n| n.to_string_lossy());
        rewrite(d, format!("undefined command {name} (in {short})"));
        d.notes.push(format!(
            "{short} is written during the build from the document's entries, one of which has {name}"
        ));
        d.help
            .push(match package_of(name.trim_start_matches('\\')) {
                Some(pkg) => format!("{name} is defined by the {pkg} package, which is not loaded"),
                // An `\index` that a macro writes.
                None if file.ends_with(".ind") => format!(
                    "look for |{} in the \\index entries: the text after | names a command that \
                 formats the page number, and a subentry takes ! instead",
                    name.trim_start_matches('\\')
                ),
                None => format!("look for {name} in the entries"),
            });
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
pub(super) fn add_package_fix(ctx: &Context, pkg: &str) -> Option<Fix> {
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
pub(super) fn unknown_environment(d: &mut Diagnostic, ctx: &Context, st: &mut State) -> bool {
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
pub(super) fn ended_by(message: &str) -> Option<(&str, &str)> {
    let rest = message.strip_prefix("\\begin{")?;
    let (open, rest) = rest.split_once('}')?;
    let (_, closing) = rest.split_once("ended by \\end{")?;
    Some((open, closing.strip_suffix('}')?))
}

/// \begin…\end mismatches.
pub(super) fn environments(d: &mut Diagnostic, ctx: &Context, _: &mut State) -> bool {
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
