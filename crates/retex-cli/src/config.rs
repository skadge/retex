//! The user's configuration file, `retex.toml`, and `retex config`.
//!
//! The file is in the platform's configuration directory:
//! `$XDG_CONFIG_HOME/retex/retex.toml` (`~/.config/retex/retex.toml`),
//! `~/Library/Application Support/retex/retex.toml` on macOS,
//! `%APPDATA%\retex\retex.toml` on Windows; `RETEX_CONFIG` names
//! another file. It is TOML, of which retex reads tables (`[packages]`)
//! and `key = "string"` lines, with `#` comments:
//!
//! ```toml
//! [texlive]
//! year = "2026"        # as --tl=2026
//!
//! [packages]
//! download = "never"   # or "ask" (the default), "always"
//! repository = "https://mirror.example.org/texlive/tlnet"
//! ```

use std::path::PathBuf;
use std::process::ExitCode;

/// The settings retex knows, with their values (empty: any string) and
/// what they do.
pub const SETTINGS: &[(&str, &[&str], &str)] = &[
    (
        "packages.download",
        &["ask", "always", "never"],
        "on a missing TeX Live package, ask whether to download it (ask, the default), \
         download it (always) or not (never)",
    ),
    (
        "texlive.year",
        &[],
        "the TeX Live year of builds, as --tl=YEAR gives it (--tl and RETEX_TL win)",
    ),
    (
        "latexmkrc.read",
        &["yes", "no"],
        "read the latexmkrc next to a document for its $makeindex, $bibtex, $biber and search paths \
         (yes, the default), or not (no); --no-latexmkrc for one build",
    ),
    (
        "packages.repository",
        &[],
        "the TeX Live repository packages come from (a URL or a directory)",
    ),
];

/// The configuration file's path.
pub fn path() -> Option<PathBuf> {
    let var = |name| std::env::var(name).ok().filter(|v: &String| !v.is_empty());
    if let Some(p) = var("RETEX_CONFIG") {
        return Some(p.into());
    }
    let dir = if cfg!(windows) {
        var("APPDATA").map(PathBuf::from)
    } else if cfg!(target_os = "macos") {
        var("HOME").map(|h| PathBuf::from(h).join("Library/Application Support"))
    } else {
        var("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|| var("HOME").map(|h| PathBuf::from(h).join(".config")))
    }?;
    Some(dir.join("retex").join("retex.toml"))
}

/// The settings of a file's text: `(section.key, value)`, in order.
pub fn parse(text: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut section = String::new();
    for line in text.lines() {
        let line = strip_comment(line).trim();
        if let Some(s) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            section = s.trim().to_owned();
        } else if let Some((k, v)) = line.split_once('=') {
            let key = if section.is_empty() {
                k.trim().to_owned()
            } else {
                format!("{section}.{}", k.trim())
            };
            out.push((key, unquote(v.trim())));
        }
    }
    out
}

/// A line without its `#` comment (not inside a string: `"..."` with
/// backslash escapes, `'...'` without).
fn strip_comment(line: &str) -> &str {
    let mut quote: Option<char> = None;
    let mut escaped = false;
    for (i, c) in line.char_indices() {
        match (quote, c) {
            (Some('"'), '\\') if !escaped => {
                escaped = true;
                continue;
            }
            (Some(q), c) if c == q && !escaped => quote = None,
            (None, '"' | '\'') => quote = Some(c),
            (None, '#') => return &line[..i],
            _ => {}
        }
        escaped = false;
    }
    line
}

fn unquote(v: &str) -> String {
    if let Some(inner) = v.strip_prefix('"').and_then(|v| v.strip_suffix('"')) {
        inner.replace("\\\"", "\"").replace("\\\\", "\\")
    } else if let Some(inner) = v.strip_prefix('\'').and_then(|v| v.strip_suffix('\'')) {
        inner.to_owned()
    } else {
        v.to_owned()
    }
}

fn quote(v: &str) -> String {
    format!("\"{}\"", v.replace('\\', "\\\\").replace('"', "\\\""))
}

/// The value of `key` in the configuration file.
pub fn get(key: &str) -> Option<String> {
    let text = std::fs::read_to_string(path()?).ok()?;
    parse(&text)
        .into_iter()
        .rev()
        .find(|(k, _)| k == key)
        .map(|(_, v)| v)
}

/// `text` with `key` set to `value` (or removed, for `None`): the line
/// replaced, or added to its table, which is added if need be.
pub fn edit(text: &str, key: &str, value: Option<&str>) -> String {
    let (section, name) = key.rsplit_once('.').unwrap_or(("", key));
    let mut lines: Vec<String> = text.lines().map(str::to_owned).collect();
    let mut current = String::new();
    let mut section_end = None;
    let mut found = None;
    for (i, line) in lines.iter().enumerate() {
        let t = strip_comment(line).trim();
        if let Some(s) = t.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            current = s.trim().to_owned();
            continue;
        }
        if current == section {
            if !t.is_empty() {
                section_end = Some(i + 1);
            }
            if let Some((k, _)) = t.split_once('=')
                && k.trim() == name
            {
                found = Some(i);
            }
        }
    }
    let new_line = value.map(|v| format!("{name} = {}", quote(v)));
    match (found, new_line) {
        (Some(i), Some(l)) => lines[i] = l,
        (Some(i), None) => {
            lines.remove(i);
        }
        (None, None) => {}
        (None, Some(l)) => {
            let header = lines
                .iter()
                .position(|x| strip_comment(x).trim() == format!("[{section}]"));
            match (section.is_empty(), header) {
                (true, _) => lines.insert(0, l),
                (false, Some(h)) => lines.insert(section_end.unwrap_or(h + 1).max(h + 1), l),
                (false, None) => {
                    if lines.last().is_some_and(|x| !x.trim().is_empty()) {
                        lines.push(String::new());
                    }
                    lines.push(format!("[{section}]"));
                    lines.push(l);
                }
            }
        }
    }
    let mut out = lines.join("\n");
    out.push('\n');
    out
}

/// Sets `key` to `value` (or removes it, for `None`) in the file `file`,
/// which is made if need be, keeping the rest of its text.
pub fn write(file: &std::path::Path, key: &str, value: Option<&str>) -> std::io::Result<()> {
    let text = match std::fs::read_to_string(file) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(e),
    };
    file.parent()
        .map_or(Ok(()), std::fs::create_dir_all)
        .and_then(|()| std::fs::write(file, edit(&text, key, value)))
}

/// `retex config`: `--list`; `KEY` (prints its value); `KEY VALUE`
/// (sets it); `--unset KEY`. `--global` is accepted (there is only the
/// user's file).
pub fn run(args: &[String]) -> ExitCode {
    let mut list = false;
    let mut unset = false;
    let mut rest = Vec::new();
    for a in args {
        match a.as_str() {
            "--global" => {}
            "--list" | "-l" => list = true,
            "--unset" => unset = true,
            "-h" | "--help" => {
                print!("{}", help());
                return ExitCode::SUCCESS;
            }
            s if s.starts_with('-') => {
                eprintln!("retex config: unknown option {s}\n{}", help());
                return ExitCode::from(2);
            }
            _ => rest.push(a.as_str()),
        }
    }
    let Some(file) = path() else {
        eprintln!("retex config: no configuration directory (HOME is not set)");
        return ExitCode::from(2);
    };
    let text = std::fs::read_to_string(&file).unwrap_or_default();
    if list {
        for (k, v) in parse(&text) {
            println!("{k} = {v}");
        }
        return ExitCode::SUCCESS;
    }
    let (key, value) = match rest.as_slice() {
        [k] => (*k, None),
        [k, v] if !unset => (*k, Some(*v)),
        _ => {
            eprint!("{}", help());
            return ExitCode::from(2);
        }
    };
    let Some((_, values, _)) = SETTINGS.iter().find(|(k, _, _)| *k == key) else {
        eprintln!(
            "retex config: unknown setting {key}; the settings are {}",
            SETTINGS.iter().map(|s| s.0).collect::<Vec<_>>().join(", ")
        );
        return ExitCode::from(2);
    };
    if value.is_none() && !unset {
        return match parse(&text).into_iter().rev().find(|(k, _)| k == key) {
            Some((_, v)) => {
                println!("{v}");
                ExitCode::SUCCESS
            }
            None => ExitCode::from(1),
        };
    }
    if let Some(v) = value
        && !values.is_empty()
        && !values.contains(&v)
    {
        eprintln!(
            "retex config: {key} takes {}, not {v:?}",
            match values.split_last() {
                Some((last, init)) if !init.is_empty() => format!("{} or {last}", init.join(", ")),
                _ => values.join(""),
            }
        );
        return ExitCode::from(2);
    }
    if key == "texlive.year"
        && let Some(v) = value
        && let Err(v) = retex_texlive::year::parse_year(v)
    {
        eprintln!("retex config: texlive.year takes a TeX Live year such as 2026, not {v:?}");
        return ExitCode::from(2);
    }
    match write(&file, key, value) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("retex config: {}: {e}", file.display());
            ExitCode::from(1)
        }
    }
}

fn help() -> String {
    let mut s = String::from(
        "Usage: retex config [--global] KEY [VALUE]   show or set a setting\n\
         \x20      retex config [--global] --unset KEY  remove a setting\n\
         \x20      retex config --list                  show all settings\n\nSettings:\n",
    );
    for (k, _, what) in SETTINGS {
        s.push_str(&format!("  {k:<22} {what}\n"));
    }
    if let Some(p) = path() {
        s.push_str(&format!("\nFile: {}\n", p.display()));
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reading() {
        let text = "# retex\n[packages]\ndownload = \"never\" # no\nrepository='/srv/tl#1'\n";
        assert_eq!(
            parse(text),
            vec![
                ("packages.download".to_owned(), "never".to_owned()),
                ("packages.repository".to_owned(), "/srv/tl#1".to_owned()),
            ]
        );
    }

    #[test]
    fn editing() {
        let t = edit("", "packages.download", Some("never"));
        assert_eq!(t, "[packages]\ndownload = \"never\"\n");
        let t = edit(&t, "packages.download", Some("auto"));
        assert_eq!(t, "[packages]\ndownload = \"auto\"\n");
        let t = edit(&t, "packages.repository", Some("/srv/tl"));
        assert_eq!(
            t,
            "[packages]\ndownload = \"auto\"\nrepository = \"/srv/tl\"\n"
        );
        let t = edit(&t, "packages.download", None);
        assert_eq!(t, "[packages]\nrepository = \"/srv/tl\"\n");
        // Other tables and comments stay.
        let t = edit(
            "# mine\n[other]\nx = 1\n",
            "packages.download",
            Some("never"),
        );
        assert_eq!(
            t,
            "# mine\n[other]\nx = 1\n\n[packages]\ndownload = \"never\"\n"
        );
        assert_eq!(parse(&t)[1], ("packages.download".into(), "never".into()));
    }

    #[test]
    fn writing() {
        let dir = std::env::temp_dir().join(format!("retex-config-{}", std::process::id()));
        let file = dir.join("sub").join("retex.toml");
        write(&file, "packages.download", Some("always")).unwrap();
        assert_eq!(
            std::fs::read_to_string(&file).unwrap(),
            "[packages]\ndownload = \"always\"\n"
        );
        std::fs::write(&file, "# mine\n[packages]\ndownload = \"ask\" # x\n").unwrap();
        write(&file, "packages.download", Some("never")).unwrap();
        assert_eq!(
            std::fs::read_to_string(&file).unwrap(),
            "# mine\n[packages]\ndownload = \"never\"\n"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
