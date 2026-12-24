//! Files that are missing or cannot be read.

use std::path::{Path, PathBuf};

use super::source::{find_after, line_of, locate, marked_cs};
use super::{Context, OUTPUT_DIR, State, rewrite};
use retex_engine::diag::{Diagnostic, Severity};
use retex_lsp::scan::code_of;

/// The `svg` package's `\includesvg` of a file that is not there.
pub(super) fn missing_svg(d: &mut Diagnostic, ctx: &Context, _: &mut State) -> bool {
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
pub(super) fn unreadable_image(d: &mut Diagnostic, _: &Context, st: &mut State) -> bool {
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

/// The file name of LaTeX's "File `x' not found." message.
pub(super) fn file_not_found(message: &str) -> Option<&str> {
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
pub(super) fn missing_file(d: &mut Diagnostic, ctx: &Context, st: &mut State) -> bool {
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
pub(super) fn graphicspath(ctx: &Context, file: Option<&str>) -> Vec<String> {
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
pub(super) fn shown_dir(ctx: &Context, path: &Path) -> String {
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
pub(super) fn find_in_project(root: &Path, name: &str) -> Vec<PathBuf> {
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
pub(super) fn walk(dir: &Path, depth: usize, f: &mut impl FnMut(&Path)) {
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
