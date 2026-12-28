//! The files a job leaves beside its document: the auxiliary directory, the
//! remembered identity, and the first line that names them.

use crate::cmdline::Args;
use crate::{cache_dir, cmdline};

/// The file of a document's auxiliary directory that keeps the identity
/// an earlier build chose after a failure in LuaTeX's (`pdflatex`, then
/// the reason on the next line).
pub(crate) const IDENTITY_FILE: &str = "identity";

/// The reason an earlier build of the document ran in the pdfTeX identity
/// ([`IDENTITY_FILE`]). Only a build that keeps its auxiliary files in
/// `.retex/` remembers it: with `--no-aux-dir` or `-output-directory`
/// the directory is neither read nor created (#95).
pub(crate) fn remembered_identity(args: &Args) -> Option<String> {
    if !remembers_identity(args) {
        return None;
    }
    let text = std::fs::read_to_string(aux_dir_path(args)?.join(IDENTITY_FILE)).ok()?;
    let mut lines = text.lines();
    (lines.next()? == "pdflatex").then(|| lines.next().unwrap_or("").to_owned())
}

/// The directory for the auxiliary files of the job in the default mode:
/// `.retex/<job>-<hash>`, where the hash identifies the main file by its
/// absolute path (one directory per document, kept from build to build).
/// `None` if the main file cannot be determined from the command line.
/// The directory is created, with a `.gitignore` in `.retex/`.
pub(crate) fn aux_dir(args: &Args) -> Option<std::path::PathBuf> {
    let dir = aux_dir_path(args)?;
    std::fs::create_dir_all(&dir).ok()?;
    // Keep the directory out of version control.
    let ignore = std::path::Path::new(".retex").join(".gitignore");
    if !ignore.exists() {
        let _ = std::fs::write(&ignore, "*\n");
    }
    Some(dir)
}

/// Whether a build reads and writes [`IDENTITY_FILE`]: only one whose
/// auxiliary files go to `.retex/`.
pub(crate) fn remembers_identity(args: &Args) -> bool {
    !args.no_aux_dir && args.output_dir.is_none()
}

/// The path of [`aux_dir`], which is not created.
pub(crate) fn aux_dir_path(args: &Args) -> Option<std::path::PathBuf> {
    use std::path::{Path, PathBuf};
    let first = args.rest.first()?;
    if first.starts_with(['\\', '&']) {
        return None;
    }
    let file = [PathBuf::from(first), PathBuf::from(format!("{first}.tex"))]
        .into_iter()
        .find(|p| p.is_file())?;
    let abs = std::fs::canonicalize(&file).ok()?;
    let job = match &args.job_name {
        Some(j) => j.clone(),
        None => file.file_stem()?.to_string_lossy().into_owned(),
    };
    Some(Path::new(".retex").join(aux_dir_name(&abs, &job)))
}

/// The name of the directory under `.retex/` of job `job` of the main
/// file `abs` (an absolute, canonical path): `<job>-<hash>`.
pub(crate) fn aux_dir_name(abs: &std::path::Path, job: &str) -> String {
    let hash = retex_engine::files::content_hash(abs.to_string_lossy().as_bytes());
    format!("{job}-{:08x}", hash as u32)
}

/// Lexically normalizes a path relative to the current directory, so that
/// `./x.aux` and `x.aux` compare equal.
pub(crate) fn normalize(p: &std::path::Path) -> std::path::PathBuf {
    let abs = if p.is_absolute() {
        p.to_path_buf()
    } else {
        std::env::current_dir().unwrap_or_default().join(p)
    };
    let mut out = std::path::PathBuf::new();
    for c in abs.components() {
        match c {
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// Writes file `path` of the cache under another name, then gives it its
/// own: another retex that reads it meanwhile never finds a part of it.
fn write_whole(path: &std::path::Path, text: &str) -> std::io::Result<()> {
    let tmp = path.with_extension(format!("tmp{}", retex_kpath::process_id()));
    std::fs::write(&tmp, text)?;
    // (Windows can refuse to replace a file while another process reads
    // it, which takes a moment. The other may have written the same.)
    let mut tries = 0;
    loop {
        match std::fs::rename(&tmp, path) {
            Err(_) if std::fs::read(path).is_ok_and(|t| t == text.as_bytes()) => {
                let _ = std::fs::remove_file(&tmp);
                return Ok(());
            }
            Err(_) if tries < 100 => {
                tries += 1;
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            r => {
                return r.inspect_err(|_| {
                    let _ = std::fs::remove_file(&tmp);
                });
            }
        }
    }
}

/// `--output-format=odp` or `odt`: the code that loads retex-odf's
/// support code (it marks the document's structure for the conversion).
pub(crate) fn odf_prelude(args: &Args) -> Option<String> {
    if !args
        .output_format
        .is_some_and(cmdline::OutputFormat::is_odf)
        || args.ini
    {
        return None;
    }
    let dir = cache_dir().join("odf");
    std::fs::create_dir_all(&dir).ok()?;
    let path = dir.join(format!("retex-odf-{}.lua", env!("CARGO_PKG_VERSION")));
    if std::fs::read_to_string(&path).ok().as_deref() != Some(retex_odf::SUPPORT) {
        write_whole(&path, retex_odf::SUPPORT).ok()?;
    }
    let p = path.to_string_lossy().replace('\\', "/");
    if p.contains(['"', '%', '#', '{', '}', '\\']) {
        return None;
    }
    // The text documents' formats mark what presentations keep drawn
    // (tcolorbox's boxes of text, verbatim lines).
    let text = !matches!(
        args.output_format,
        Some(cmdline::OutputFormat::Odp | cmdline::OutputFormat::Pptx)
    );
    let set = if text {
        "retexodf = {text = true} "
    } else {
        ""
    };
    // The format's name, for the document (the library's builds are for
    // several formats).
    let name = match args.output_format {
        Some(f) if !args.embedded => format!("\\def\\retexoutput{{{}}}", f.ext()),
        _ => String::new(),
    };
    Some(format!("\\directlua{{{set}dofile(\"{p}\")}}{name}"))
}

/// TeX's first line from the command line's words, joined with spaces as
/// web2c does, a word with a space in it (a file name such as
/// `Robots with personality.tex`) in double quotes, so that TeX reads it
/// as one file name and not as `Robots` followed by text. On Windows, a
/// file's path written with backslashes (`C:\docs\paper.tex`) is given
/// to TeX with forward slashes, which TeX does not read as commands (#94).
pub(crate) fn first_line(words: &[String]) -> String {
    first_line_with(words, cfg!(windows))
}

/// [`first_line`], with the backslashes of file paths turned into slashes
/// if `windows`.
fn first_line_with(words: &[String], windows: bool) -> String {
    words
        .iter()
        .map(|w| {
            let w = if windows && w.contains('\\') && !w.starts_with(['\\', '&']) && names_a_file(w)
            {
                w.replace('\\', "/")
            } else {
                w.clone()
            };
            if w.contains(char::is_whitespace) && !w.starts_with(['\\', '&', '"']) {
                format!("\"{w}\"")
            } else {
                w
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Whether the command-line word `w` names a file, as is or with `.tex`
/// added.
fn names_a_file(w: &str) -> bool {
    let w = w.trim_matches('"');
    std::path::Path::new(w).is_file() || std::path::Path::new(&format!("{w}.tex")).is_file()
}

/// The first line and job name that run `preludes` (retex-odf's support
/// code, `--accessible`'s `\DocumentMetadata`) before the document, whose
/// name stays the job's; `None` without preludes.
pub(crate) fn prelude_first_line(
    args: &Args,
    preludes: &[String],
) -> Option<(String, Option<String>)> {
    if preludes.is_empty() {
        return None;
    }
    let mut parts = args.rest.clone();
    let fmt = if parts.first()?.starts_with('&') {
        Some(parts.remove(0))
    } else {
        None
    };
    let doc = first_line(&parts);
    let job = args.job_name.clone().or_else(|| {
        let first = parts.first().filter(|f| !f.starts_with('\\'))?;
        let stem = std::path::Path::new(first).file_stem()?;
        Some(stem.to_string_lossy().into_owned())
    });
    let doc = if doc.starts_with('\\') {
        doc
    } else {
        format!("\\input {doc}")
    };
    let line = format!("{}{doc}", preludes.concat());
    Some((
        match fmt {
            Some(f) => format!("{f} {line}"),
            None => line,
        },
        job,
    ))
}

#[cfg(test)]
mod first_line_tests {
    use super::first_line;

    #[test]
    fn a_file_name_with_spaces_is_one_name_on_tex_s_first_line() {
        let words = |w: &[&str]| w.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        assert_eq!(
            first_line(&words(&["Robots with personality.tex"])),
            "\"Robots with personality.tex\""
        );
        // Commands, a format and names already quoted are left as they are.
        assert_eq!(
            first_line(&words(&["&lualatex", "\\input", "a.tex"])),
            "&lualatex \\input a.tex"
        );
        assert_eq!(first_line(&words(&["\"a b.tex\""])), "\"a b.tex\"");
    }

    #[test]
    fn a_windows_path_with_backslashes_is_given_with_slashes() {
        let dir = std::env::temp_dir().join(format!("retex-first-line-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        // On Windows `sub\hello.tex` is a file in a folder; elsewhere a
        // file name with a backslash in it, which the conversion finds
        // as well.
        let file = if cfg!(windows) {
            dir.join("sub").join("hello.tex")
        } else {
            dir.join("sub\\hello.tex")
        };
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, "").unwrap();
        let word = format!("{}{}sub\\hello", dir.display(), std::path::MAIN_SEPARATOR);
        let words = |w: &[&str]| w.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        assert_eq!(
            super::first_line_with(&words(&[&word]), true),
            word.replace('\\', "/")
        );
        assert_eq!(super::first_line_with(&words(&[&word]), false), word);
        // Commands keep their backslashes; a word that names no file too.
        assert_eq!(
            super::first_line_with(&words(&["\\input", "a\\b"]), true),
            "\\input a\\b"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Runs at the same time read the support code whole, whichever of
    /// them writes it.
    #[test]
    fn files_of_the_cache_are_whole() {
        let dir = std::env::temp_dir().join(format!("retex-whole-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("support.lua");
        let texts = ["a".repeat(300_000), "b".repeat(200_000)];
        super::write_whole(&path, &texts[0]).unwrap();
        let done = std::sync::atomic::AtomicBool::new(false);
        std::thread::scope(|s| {
            let writer = s.spawn(|| {
                let r = (0..200).try_for_each(|k| super::write_whole(&path, &texts[k % 2]));
                done.store(true, std::sync::atomic::Ordering::Relaxed);
                r
            });
            while !done.load(std::sync::atomic::Ordering::Relaxed) {
                // (On Windows, a file being replaced may not open.)
                if let Ok(text) = std::fs::read_to_string(&path) {
                    assert!(texts.contains(&text), "{} bytes", text.len());
                }
                std::thread::sleep(std::time::Duration::from_micros(200));
            }
            writer.join().unwrap().unwrap();
        });
        let _ = std::fs::remove_dir_all(&dir);
    }
}
