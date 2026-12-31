//! What retex takes from a latexmk configuration file: the commands that
//! make the index (`$makeindex`) and the bibliography (`$bibtex`,
//! `$biber`), so that a project set up for latexmk
//! (`$makeindex = 'texindy -L french -C utf8 %O -o %D %S';`) gets the
//! same index and bibliography with retex, and the search paths
//! `TEXINPUTS`, `LUAINPUTS`, `BIBINPUTS`, `BSTINPUTS` and `TEXFONTS` that
//! `ensure_path('TEXINPUTS', './style//');` or an assignment to
//! `$ENV{'TEXINPUTS'}` sets.
//!
//! The files read are `latexmkrc` and `.latexmkrc` in the document's
//! directory, the project's own configuration; the user's
//! (`~/.latexmkrc`) is not read, so that a build does not depend on the
//! machine it runs on. The last assignment wins, the first file before the
//! second. A value is a single- or double-quoted string (without Perl's
//! interpolation); a command that latexmk runs as a Perl subroutine
//! (`internal ...`) is left out.

use std::path::{Path, PathBuf};

use retex_engine::diag::{Diagnostic, Severity};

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

/// The search paths a configuration file can set: for TeX, for Lua files,
/// for BibTeX and biber, and for the fonts of every format.
pub const SEARCH_PATHS: [&str; 5] = [
    "TEXINPUTS",
    "LUAINPUTS",
    "BIBINPUTS",
    "BSTINPUTS",
    "TEXFONTS",
];

/// A search path after the configuration files ([`search_path`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SearchPath {
    /// The variable's value; `None` when it is not set.
    pub value: Option<String>,
    /// Whether a line of the files set it.
    pub changed: bool,
    /// The lines (from 1) that set it in a way retex does not read.
    pub unread: Vec<(PathBuf, usize)>,
}

/// The search path `var` had as `value`, after the configuration files
/// next to the document whose main file is in `doc_dir`. The statements
/// read, in order, are `ensure_path('VAR', 'dir', ...);` and
/// `$ENV{'VAR'} = './dir//:' . $ENV{'VAR'};` (also with `.=`), with one
/// statement on one line and quoted strings, variables of the environment
/// and `$search_path_separator` in the value.
pub fn search_path(doc_dir: &Path, var: &str, value: Option<String>) -> SearchPath {
    let mut path = SearchPath {
        value,
        ..SearchPath::default()
    };
    for rc in ["latexmkrc", ".latexmkrc"] {
        let file = doc_dir.join(rc);
        if let Ok(text) = std::fs::read_to_string(&file) {
            for line in read_search_path(&text, var, &mut path) {
                path.unread.push((file.clone(), line));
            }
        }
    }
    path
}

/// Applies the statements of `text` to `path`, the search path `var`;
/// the lines that set it in another way.
fn read_search_path(text: &str, var: &str, path: &mut SearchPath) -> Vec<usize> {
    let mut unread = Vec::new();
    // Inside a block (`if (...) {`), whether an assignment runs is not
    // known.
    let mut depth = 0usize;
    for (n, line) in text.lines().enumerate() {
        let (statements, opened, closed) = statements(line);
        for code in statements {
            if let Some(dirs) = ensure_path_call(code, var, path.value.as_deref()) {
                path.value = Some(ensure_path(path.value.take(), &dirs));
                path.changed = true;
            } else if let Some(value) = assignment(code, var, path.value.as_deref())
                && depth == 0
            {
                path.value = Some(value);
                path.changed = true;
            } else if sets(code, var) && unread.last() != Some(&(n + 1)) {
                unread.push(n + 1);
            }
        }
        depth = (depth + opened).saturating_sub(closed);
    }
    unread
}

/// The statements of a line of Perl, without its comment, and how many
/// braces it opens and closes.
fn statements(line: &str) -> (Vec<&str>, usize, usize) {
    let mut out = Vec::new();
    let (mut start, mut end) = (0, line.len());
    let (mut opened, mut closed) = (0, 0);
    let mut quote = None;
    for (i, c) in line.char_indices() {
        match (quote, c) {
            (Some(q), _) if c == q => quote = None,
            (Some(_), _) => {}
            (None, '\'' | '"') => quote = Some(c),
            (None, '#') => {
                end = i;
                break;
            }
            (None, ';') => {
                out.push(line[start..i].trim());
                start = i + 1;
            }
            (None, '{') => opened += 1,
            (None, '}') => closed += 1,
            _ => {}
        }
    }
    out.push(line[start..end].trim());
    out.retain(|s| !s.is_empty());
    (out, opened, closed)
}

/// Whether the statement `code` seems to set `var`.
fn sets(code: &str, var: &str) -> bool {
    if code.contains("ensure_path") && code.contains(var) {
        return true;
    }
    code.match_indices("$ENV").any(|(i, _)| {
        env_variable(&code[i..]).is_some_and(|(name, after)| {
            let after = after.trim_start();
            let after = ["||", "//", "."]
                .iter()
                .find_map(|op| after.strip_prefix(op))
                .unwrap_or(after);
            name == var
                && after.starts_with('=')
                && !after.starts_with("==")
                && !after.starts_with("=~")
        })
    })
}

/// The folders of `code` when it is an `ensure_path` call for `var`,
/// whose value is `old`.
fn ensure_path_call(code: &str, var: &str, old: Option<&str>) -> Option<Vec<String>> {
    let rest = code.strip_prefix("ensure_path")?.trim_start();
    let mut rest = rest.strip_prefix('(')?.trim_start();
    let mut args = Vec::new();
    while let Some(quote) = rest.chars().next().filter(|c| *c == '\'' || *c == '"') {
        let (value, after) = rest[1..].split_once(quote)?;
        let literal = &rest[..value.len() + 2];
        args.push(string(literal, var, old).unwrap_or_else(|| value.to_owned()));
        rest = after.trim_start();
        rest = rest.strip_prefix(',').unwrap_or(rest).trim_start();
    }
    (rest.starts_with(')') && args.len() > 1 && args[0] == var).then(|| args.split_off(1))
}

/// The value the statement `code` gives `var`, whose value is `old`, when
/// it is an assignment to `$ENV{'VAR'}`.
fn assignment(code: &str, var: &str, old: Option<&str>) -> Option<String> {
    let (name, rest) = env_variable(code)?;
    if name != var {
        return None;
    }
    let rest = rest.trim_start();
    if let Some(added) = rest.strip_prefix(".=") {
        let added = string(added, var, old)?;
        return Some(format!("{}{added}", old.unwrap_or_default()));
    }
    string(rest.strip_prefix('=')?, var, old)
}

/// The name in `$ENV{'NAME'}` (quoted or not) at the start of `code`, and
/// what follows.
fn env_variable(code: &str) -> Option<(&str, &str)> {
    let (name, rest) = code
        .strip_prefix("$ENV")?
        .trim_start()
        .strip_prefix('{')?
        .split_once('}')?;
    let name = name.trim();
    let name = ['\'', '"']
        .iter()
        .find_map(|q| name.strip_prefix(*q)?.strip_suffix(*q))
        .unwrap_or(name);
    let word = |c: char| c.is_ascii_alphanumeric() || c == '_';
    (!name.is_empty() && name.chars().all(word)).then_some((name, rest))
}

/// The variable at the start of `code` and what follows: one of the
/// environment (empty when not set; `var` has the value `old`) or latexmk's
/// `$search_path_separator`.
fn variable_value<'a>(code: &'a str, var: &str, old: Option<&str>) -> Option<(String, &'a str)> {
    if let Some(rest) = code.strip_prefix("$search_path_separator") {
        return Some((if cfg!(windows) { ";" } else { ":" }.to_owned(), rest));
    }
    let (name, rest) = env_variable(code)?;
    let value = if name == var {
        old.unwrap_or_default().to_owned()
    } else {
        std::env::var(name).unwrap_or_default()
    };
    Some((value, rest))
}

/// The value of a Perl expression made of strings and variables joined by
/// `.`; `None` for any other.
fn string(code: &str, var: &str, old: Option<&str>) -> Option<String> {
    let mut out = String::new();
    let mut rest = code.trim();
    loop {
        if let Some(r) = rest.strip_prefix('\'') {
            let (text, after) = r.split_once('\'')?;
            if text.contains("\\\\") || text.ends_with('\\') {
                return None;
            }
            out.push_str(text);
            rest = after;
        } else if let Some(r) = rest.strip_prefix('"') {
            rest = r;
            loop {
                match rest.chars().next()? {
                    '"' => break,
                    '\\' | '@' => return None,
                    '$' => {
                        let (value, after) = variable_value(rest, var, old)?;
                        out.push_str(&value);
                        rest = after;
                    }
                    c => {
                        out.push(c);
                        rest = &rest[c.len_utf8()..];
                    }
                }
            }
            rest = &rest[1..];
        } else {
            let (value, after) = variable_value(rest, var, old)?;
            out.push_str(&value);
            rest = after;
        }
        rest = rest.trim_start();
        if rest.is_empty() {
            return Some(out);
        }
        rest = rest.strip_prefix('.')?.trim_start();
    }
}

/// The warnings for the lines that set a search path in a way retex does
/// not read, in the files next to the document whose main file is in
/// `doc_dir`.
pub fn unread_search_paths(doc_dir: &Path) -> Vec<Diagnostic> {
    let mut out = Vec::new();
    for var in SEARCH_PATHS {
        for (file, line) in search_path(doc_dir, var, None).unread {
            let mut d = Diagnostic::new(
                Severity::Warning,
                format!("this line sets {var} in a way retex does not read: it is left out"),
            );
            d.origin = Some("latexmkrc".to_owned());
            d.source = std::fs::read_to_string(&file)
                .ok()
                .and_then(|t| t.lines().nth(line - 1).map(str::to_owned));
            d.line = u32::try_from(line).ok();
            d.file = Some(file.to_string_lossy().into_owned());
            d.help.push(format!(
                "`ensure_path('{var}', './folder//');` on a line of its own adds a folder, for \
                 latexmk too"
            ));
            out.push(d);
        }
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

    /// The value of `var` after `rc`, and the lines not read.
    fn read(rc: &str, var: &str, old: Option<&str>) -> (Option<String>, Vec<usize>) {
        let mut path = SearchPath {
            value: old.map(str::to_owned),
            ..SearchPath::default()
        };
        let unread = read_search_path(rc, var, &mut path);
        (path.value, unread)
    }

    #[test]
    fn assignments_to_the_environment() {
        let value = |rc: &str, old| read(rc, "BIBINPUTS", old);
        let some = |s: &str| (Some(s.to_owned()), vec![]);
        for rc in [
            "$ENV{'BIBINPUTS'}='./bib//:' . $ENV{'BIBINPUTS'};",
            "  $ENV{BIBINPUTS} = \"./bib//:$ENV{BIBINPUTS}\"; # a comment; with 'more",
            "$ENV{\"BIBINPUTS\"} = './bib//' . ':'.$ENV{ 'BIBINPUTS' }",
        ] {
            assert_eq!(value(rc, None), some("./bib//:"), "{rc}");
            assert_eq!(value(rc, Some("x:")), some("./bib//:x:"), "{rc}");
        }
        assert_eq!(value("$ENV{BIBINPUTS} .= ':b';", Some("a")), some("a:b"));
        assert_eq!(
            value("$ENV{BIBINPUTS} = 'a:'; $ENV{BIBINPUTS} .= 'b';", None),
            some("a:b")
        );
        // Another variable, or no assignment.
        let rc = "$ENV{'TEXINPUTS'} = 'a:';\nprint $ENV{BIBINPUTS};\n\
                  # $ENV{BIBINPUTS} = f();\nprint 1 if $ENV{BIBINPUTS} == 2;\n";
        assert_eq!(value(rc, None), (None, vec![]));
    }

    #[test]
    fn search_paths_not_read() {
        for line in [
            "$ENV{TEXINPUTS} = join(':', 'a', 'b');",
            "$ENV{TEXINPUTS} = \"$dir:\";",
            "$ENV{TEXINPUTS} = 'a:' if -d 'a';",
            "$ENV{TEXINPUTS} ||= 'a:';",
            "if ($x) { $ENV{TEXINPUTS} = 'a:'; }",
            "ensure_path('TEXINPUTS', $dir);",
        ] {
            let rc = format!("$x = 1;\n{line}\n");
            assert_eq!(read(&rc, "TEXINPUTS", None), (None, vec![2]), "{line}");
            assert_eq!(read(&rc, "BIBINPUTS", None), (None, vec![]), "{line}");
        }
        let rc = "if ($^O eq 'MSWin32') {\n  $ENV{TEXINPUTS} = 'a;';\n}\n$ENV{TEXINPUTS} = 'b:';\n";
        assert_eq!(
            read(rc, "TEXINPUTS", None),
            (Some("b:".to_owned()), vec![2])
        );
    }

    #[test]
    fn ensure_path_calls_and_values() {
        let rc = "ensure_path('TEXINPUTS', './style//');\n# ensure_path('TEXINPUTS', 'no//');\n\
                  ensure_path( \"BIBINPUTS\", './bib//' );\nensure_path(\"TEXINPUTS\", 'a', \"b\")\n";
        let sep = if cfg!(windows) { ";" } else { ":" };
        assert_eq!(
            read(rc, "TEXINPUTS", None),
            (Some(["a", "b", "./style//", ""].join(sep)), vec![])
        );
        assert_eq!(
            read(rc, "BIBINPUTS", None),
            (Some(["./bib//", ""].join(sep)), vec![])
        );
        assert_eq!(read(rc, "BSTINPUTS", None), (None, vec![]));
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
