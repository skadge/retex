//! Fonts, and external programs.

use std::path::{Path, PathBuf};

use super::files::{shown_dir, walk};
use super::pages::is_beamer;
use super::references::{project_packages, project_sources};
use super::source::{find_after, locate};
use super::{Context, State, rewrite};
use retex_engine::diag::Diagnostic;
use retex_lsp::scan::code_of;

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
pub(super) fn fonts(d: &mut Diagnostic, ctx: &Context, _: &mut State) -> bool {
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
pub(super) fn shell_escape(d: &mut Diagnostic, ctx: &Context, st: &mut State) -> bool {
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

/// "Font shape `X' undefined using `Y' instead".
pub(super) fn font_shapes(d: &mut Diagnostic, ctx: &Context, _: &mut State) -> bool {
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
