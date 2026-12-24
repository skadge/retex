//! Lists, the preamble, options of packages and classes, numbers, definitions
//! and tables.

use std::path::Path;

use super::files::edit_distance;
use super::source::{command_before, find_after, locate, marked_cs};
use super::{Context, State, rewrite};
use retex_engine::diag::{Diagnostic, Severity};
use retex_lsp::scan::code_of;

/// `\item` outside lists, `\\` with no line to end.
pub(super) fn lists_and_lines(d: &mut Diagnostic, _: &Context, _: &mut State) -> bool {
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
pub(super) fn preamble(d: &mut Diagnostic, _: &Context, _: &mut State) -> bool {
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
pub(super) fn option_clash(d: &mut Diagnostic, ctx: &Context, _: &mut State) -> bool {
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
pub(super) fn unknown_option(d: &mut Diagnostic, ctx: &Context, _: &mut State) -> bool {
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
pub(super) fn unused_global_options(d: &mut Diagnostic, ctx: &Context, _: &mut State) -> bool {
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
pub(super) fn endless_expansion(d: &mut Diagnostic, _ctx: &Context, _st: &mut State) -> bool {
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
pub(super) fn numbers_and_units(d: &mut Diagnostic, ctx: &Context, st: &mut State) -> bool {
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
pub(super) fn definitions(d: &mut Diagnostic, ctx: &Context, _: &mut State) -> bool {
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
pub(super) fn tables_and_floats(d: &mut Diagnostic, _: &Context, _: &mut State) -> bool {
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
