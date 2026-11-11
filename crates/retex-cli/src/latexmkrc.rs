//! What retex takes from a latexmk configuration file: the command that
//! makes the index (`$makeindex`), so that a project set up for latexmk
//! (`$makeindex = 'texindy -L french -C utf8 %O -o %D %S';`) gets the
//! same index with retex.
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

/// Says once per build, with the summary and at the end of the log
/// `log`, that the index is a `latexmkrc`'s; the log gets it after each
/// pass (each pass writes a new log).
pub fn announce(msg: &str, log: &Path) {
    static SHOWN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    if !SHOWN.swap(true, std::sync::atomic::Ordering::Relaxed) {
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
    let mut found = None;
    for name in ["latexmkrc", ".latexmkrc"] {
        let file = doc_dir.join(name);
        if let Ok(text) = std::fs::read_to_string(&file)
            && let Some((template, line)) = variable(&text, "makeindex")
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
