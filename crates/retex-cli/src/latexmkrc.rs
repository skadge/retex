//! What retex takes from a latexmk configuration file: the commands that
//! make the index (`$makeindex`) and the bibliography (`$bibtex`,
//! `$biber`), so that a project set up for latexmk
//! (`$makeindex = 'texindy -L french -C utf8 %O -o %D %S';`) gets the
//! same index and bibliography with retex, and the folders
//! `ensure_path('TEXINPUTS', './style//');` adds to TeX's search path.
//!
//! The files read are `latexmkrc` and `.latexmkrc` in the document's
//! directory, the project's own configuration; the user's
//! (`~/.latexmkrc`) is not read, so that a build does not depend on the
//! machine it runs on. The last assignment wins, the first file before the
//! second. A value is a single- or double-quoted string (without Perl's
//! interpolation); a command that latexmk runs as a Perl subroutine
//! (`internal ...`) is left out.

use std::path::{Path, PathBuf};

/// A command of a configuration file, with where it was found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Setting {
    /// The command as written, with latexmk's placeholders.
    pub template: String,
    pub file: PathBuf,
    /// 1-based.
    pub line: usize,
}

/// Says once per build, with the summary, and at the end of the log
/// `log`, that a command is a `latexmkrc`'s; the log gets it after each
/// pass (each pass writes a new log).
pub fn announce(msg: &str, log: &Path) {
    static SHOWN: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());
    let first = SHOWN.lock().is_ok_and(|mut s| {
        let new = !s.iter().any(|m| m == msg);
        if new {
            s.push(msg.to_owned());
        }
        new
    });
    if first {
        crate::report::build_note(msg.to_owned());
    }
    if let Ok(mut f) = std::fs::OpenOptions::new().append(true).open(log) {
        use std::io::Write;
        let _ = writeln!(
            f,
            "\nretex: {msg} (latexmkrc; --no-latexmkrc leaves it out)."
        );
    }
}

/// `$makeindex` of the configuration files next to the document whose
/// main file is in `doc_dir`.
pub fn makeindex(doc_dir: &Path) -> Option<Setting> {
    setting(doc_dir, "makeindex")
}

/// `$name` (`makeindex`, `bibtex`, `biber`) of the configuration files
/// next to the document whose main file is in `doc_dir`.
pub fn setting(doc_dir: &Path, name: &str) -> Option<Setting> {
    let mut found = None;
    for rc in ["latexmkrc", ".latexmkrc"] {
        let file = doc_dir.join(rc);
        if let Ok(text) = std::fs::read_to_string(&file)
            && let Some((template, line)) = variable(&text, name)
        {
            found = Some(Setting {
                template,
                file,
                line,
            });
        }
    }
    found.filter(|s| !s.template.trim_start().starts_with("internal "))
}

/// The folders that the `ensure_path('VAR', 'dir', ...)` calls of the
/// configuration files next to the document whose main file is in
/// `doc_dir` add to the search path `var`, in the order of the calls.
pub fn ensure_paths(doc_dir: &Path, var: &str) -> Vec<Vec<String>> {
    let mut out = Vec::new();
    for rc in ["latexmkrc", ".latexmkrc"] {
        if let Ok(text) = std::fs::read_to_string(doc_dir.join(rc)) {
            out.extend(ensure_path_calls(&text, var));
        }
    }
    out
}

/// The arguments after the variable's name of the `ensure_path` calls
/// for `var` in `text` (quoted strings only, one call per line).
fn ensure_path_calls(text: &str, var: &str) -> Vec<Vec<String>> {
    let mut out = Vec::new();
    for line in text.lines() {
        let code = line.trim_start();
        let Some(rest) = code
            .strip_prefix("ensure_path")
            .map(str::trim_start)
            .and_then(|r| r.strip_prefix('('))
        else {
            continue;
        };
        let mut args = Vec::new();
        let mut rest = rest.trim_start();
        while let Some(quote) = rest.chars().next().filter(|c| *c == '\'' || *c == '"') {
            let Some((value, after)) = rest[1..].split_once(quote) else {
                break;
            };
            args.push(value.to_owned());
            rest = after.trim_start();
            rest = rest.strip_prefix(',').unwrap_or(rest).trim_start();
        }
        if !rest.starts_with(')') || args.len() < 2 || args[0] != var {
            continue;
        }
        out.push(args.split_off(1));
    }
    out
}

/// `value`, the search path `var` had, after latexmk's `ensure_path`
/// with `dirs`: the folders not in it put before it, and a path that was
/// not set made of them and an empty entry (the default path).
pub fn ensure_path(value: Option<String>, dirs: &[String]) -> String {
    let sep = if cfg!(windows) { ';' } else { ':' };
    let old = value.clone().unwrap_or_default();
    let have: Vec<&str> = old.split(sep).collect();
    let mut new: Vec<&str> = Vec::new();
    for d in dirs {
        if !have.contains(&d.as_str()) && !new.contains(&d.as_str()) {
            new.push(d);
        }
    }
    let mut out = new.join(&sep.to_string());
    match value {
        Some(v) if new.is_empty() => return v,
        Some(v) => {
            out.push(sep);
            out.push_str(&v);
        }
        None => out.push(sep),
    }
    out
}

/// The value of the last assignment `$name = '...';` in `text`, and its
/// line.
fn variable(text: &str, name: &str) -> Option<(String, usize)> {
    let mut found = None;
    for (n, line) in text.lines().enumerate() {
        let code = line.trim_start();
        if code.starts_with('#') {
            continue;
        }
        let Some(rest) = code.strip_prefix('$').and_then(|r| r.strip_prefix(name)) else {
            continue;
        };
        let Some(rest) = rest.trim_start().strip_prefix('=') else {
            continue;
        };
        let rest = rest.trim_start();
        let Some(quote) = rest.chars().next().filter(|c| *c == '\'' || *c == '"') else {
            continue;
        };
        if let Some((value, _)) = rest[1..].split_once(quote) {
            found = Some((value.to_owned(), n + 1));
        }
    }
    found
}

/// The words of `template` for the index of job `job`: latexmk's
/// placeholders `%S` (the entries, `job.idx`), `%D` (the index,
/// `job.ind`), `%B` (the job's name), `%O` (options: none) and `%%`. A
/// template without `%S` or `%B` gets `%S` at the end, as the file to
/// read.
pub fn index_command(template: &str, job: &str) -> Option<Vec<String>> {
    let quote = |s: String| {
        if s.contains(char::is_whitespace) {
            format!("\"{s}\"")
        } else {
            s
        }
    };
    let mut t = template.to_owned();
    if !t.contains("%S") && !t.contains("%B") {
        t.push_str(" %S");
    }
    let mut out = String::new();
    let mut chars = t.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '%' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('S') => out.push_str(&quote(format!("{job}.idx"))),
            Some('D') => out.push_str(&quote(format!("{job}.ind"))),
            Some('B') => out.push_str(&quote(job.to_owned())),
            Some('O') => {}
            Some('%') => out.push('%'),
            Some(other) => {
                out.push('%');
                out.push(other);
            }
            None => out.push('%'),
        }
    }
    crate::index::shell_words(&out).filter(|w| !w.is_empty())
}

/// The words of a `$bibtex` or `$biber` template for job `job`: `%S`
/// and `%B` are the job's name (both programs take it without an
/// extension), `%D` the `.bbl` file, `%O` options (none), `%%`. A
/// template without `%S` or `%B` gets the job's name at the end.
pub fn bib_command(template: &str, job: &str) -> Option<Vec<String>> {
    let quote = |s: String| {
        if s.contains(char::is_whitespace) {
            format!("\"{s}\"")
        } else {
            s
        }
    };
    let mut t = template.to_owned();
    if !t.contains("%S") && !t.contains("%B") {
        t.push_str(" %S");
    }
    let mut out = String::new();
    let mut chars = t.chars();
    while let Some(c) = chars.next() {
        if c != '%' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('S' | 'B') => out.push_str(&quote(job.to_owned())),
            Some('D') => out.push_str(&quote(format!("{job}.bbl"))),
            Some('O') => {}
            Some('%') => out.push('%'),
            Some(other) => {
                out.push('%');
                out.push(other);
            }
            None => out.push('%'),
        }
    }
    crate::index::shell_words(&out).filter(|w| !w.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_last_assignment_wins() {
        let rc = "# a comment\n$pdf_mode = 4;\n$makeindex = 'makeindex %O -o %D %S';\n\
                  #$makeindex = 'no';\n$makeindex = \"texindy -L french -C utf8 %O -o %D %S\";\n";
        assert_eq!(
            variable(rc, "makeindex"),
            Some(("texindy -L french -C utf8 %O -o %D %S".to_owned(), 5))
        );
        assert_eq!(variable("$makeindexx = 'a';", "makeindex"), None);
    }

    #[test]
    fn ensure_path_calls_and_values() {
        let rc = "ensure_path('TEXINPUTS', './style//');\n# ensure_path('TEXINPUTS', 'no//');\n\
                  ensure_path( \"BIBINPUTS\", './bib//' );\nensure_path(\"TEXINPUTS\", 'a', \"b\")\n";
        assert_eq!(
            ensure_path_calls(rc, "TEXINPUTS"),
            [
                vec!["./style//".to_owned()],
                vec!["a".to_owned(), "b".to_owned()]
            ]
        );
        assert_eq!(
            ensure_path_calls(rc, "BIBINPUTS"),
            [vec!["./bib//".to_owned()]]
        );
        if cfg!(windows) {
            return;
        }
        let d = |v: &[&str]| v.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        assert_eq!(ensure_path(None, &d(&["./style//"])), "./style//:");
        assert_eq!(ensure_path(Some("x:".into()), &d(&["a", "x"])), "a:x:");
        assert_eq!(ensure_path(Some("x:".into()), &d(&["x"])), "x:");
    }

    #[test]
    fn bib_placeholders() {
        assert_eq!(
            bib_command("bibtex8 -W -c cp1252 %O %S", "paper").unwrap(),
            ["bibtex8", "-W", "-c", "cp1252", "paper"]
        );
        assert_eq!(
            bib_command("biber --validate-datamodel", "p").unwrap(),
            ["biber", "--validate-datamodel", "p"]
        );
        assert_eq!(
            variable("$bibtex_use = 2;\n$bibtex = 'bibtex %O %S';", "bibtex"),
            Some(("bibtex %O %S".to_owned(), 2))
        );
    }

    #[test]
    fn placeholders() {
        assert_eq!(
            index_command("texindy -L french -C utf8 %O -o %D %S", "paper").unwrap(),
            [
                "texindy",
                "-L",
                "french",
                "-C",
                "utf8",
                "-o",
                "paper.ind",
                "paper.idx"
            ]
        );
        // Without %S, the entries come last.
        assert_eq!(
            index_command("makeindex -s my.ist", "p").unwrap(),
            ["makeindex", "-s", "my.ist", "p.idx"]
        );
        assert_eq!(
            index_command("xindex %B", "my paper").unwrap(),
            ["xindex", "my paper"]
        );
    }
}
