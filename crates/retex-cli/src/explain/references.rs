//! References, citations and the project's `.bib` files.

use super::files::{edit_distance, walk};
use super::source::{find_after, find_key, line_of, locate};
use super::{Context, State, rewrite};
use retex_engine::diag::Diagnostic;
use retex_lsp::scan::code_of;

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
pub(super) fn project_sources(ctx: &Context) -> Vec<(String, String)> {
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
pub(super) fn project_packages(ctx: &Context) -> Vec<(String, String)> {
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
pub(super) fn arguments_of(text: &str, cmd: &str) -> Vec<(String, u32)> {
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
pub(super) fn references(d: &mut Diagnostic, ctx: &Context, st: &mut State) -> bool {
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
