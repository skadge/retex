//! The system font directories of the fontconfig configuration, which
//! luaotfload indexes besides the TeX trees and `OSFONTDIR`.
//!
//! luaotfload's manual: "On a Linux machine it follows the paths listed in
//! the Fontconfig configuration files", `/usr/local/etc/fonts/fonts.conf`
//! and `/etc/fonts/fonts.conf`. Observed with an isolated cache: fonts in
//! `~/.fonts`, `~/.local/share/fonts` and `$XDG_DATA_HOME/fonts` are found
//! by name, but `FONTCONFIG_FILE` is not honoured.
//!
//! The `<dir>` elements are read, with `~` standing for `HOME` and
//! `prefix="xdg"` for `XDG_DATA_HOME` (by default `~/.local/share`), and
//! `<include>`d files and directories of `*.conf` files are followed.

use std::path::{Path, PathBuf};

/// The configuration files luaotfload reads.
const CONFIG_FILES: [&str; 2] = ["/usr/local/etc/fonts/fonts.conf", "/etc/fonts/fonts.conf"];

/// The system font directories, in order: on macOS and Windows the
/// platform's (luaotfload's manual: the "standard locations"), then those
/// of a fontconfig configuration, if there is one.
pub fn font_dirs() -> Vec<PathBuf> {
    let env = |name: &str| std::env::var(name).ok().filter(|v| !v.is_empty());
    let mut out = platform_dirs(&env);
    out.extend(fontconfig_dirs());
    out
}

/// The standard font directories of macOS.
#[cfg(target_os = "macos")]
fn platform_dirs(env: &dyn Fn(&str) -> Option<String>) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = env("HOME")
        .map(|h| Path::new(&h).join("Library/Fonts"))
        .into_iter()
        .collect();
    out.extend(
        [
            "/Library/Fonts",
            "/System/Library/Fonts",
            "/Network/Library/Fonts",
        ]
        .map(PathBuf::from),
    );
    out
}

/// The system and the user's font directories of Windows.
#[cfg(windows)]
fn platform_dirs(env: &dyn Fn(&str) -> Option<String>) -> Vec<PathBuf> {
    let mut out = Vec::new();
    if let Some(w) = env("WINDIR").or_else(|| env("SystemRoot")) {
        out.push(Path::new(&w).join("Fonts"));
    }
    if let Some(l) = env("LOCALAPPDATA") {
        out.push(
            Path::new(&l)
                .join("Microsoft")
                .join("Windows")
                .join("Fonts"),
        );
    }
    out
}

/// None elsewhere: fontconfig's configuration lists them.
#[cfg(not(any(target_os = "macos", windows)))]
fn platform_dirs(_env: &dyn Fn(&str) -> Option<String>) -> Vec<PathBuf> {
    Vec::new()
}

/// The font directories of the fontconfig configuration, in order.
fn fontconfig_dirs() -> Vec<PathBuf> {
    let env = |name: &str| std::env::var(name).ok().filter(|v| !v.is_empty());
    let home = env("HOME");
    let xdg_data =
        env("XDG_DATA_HOME").or_else(|| home.as_ref().map(|h| format!("{h}/.local/share")));
    let mut out = Vec::new();
    for f in CONFIG_FILES {
        read_config(
            Path::new(f),
            home.as_deref(),
            xdg_data.as_deref(),
            &mut out,
            0,
        );
    }
    out
}

fn read_config(
    file: &Path,
    home: Option<&str>,
    xdg_data: Option<&str>,
    out: &mut Vec<PathBuf>,
    depth: u32,
) {
    if depth > 8 {
        return;
    }
    if file.is_dir() {
        let Ok(entries) = std::fs::read_dir(file) else {
            return;
        };
        let mut confs: Vec<PathBuf> = entries
            .filter_map(Result::ok)
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|x| x == "conf"))
            .collect();
        confs.sort();
        for c in confs {
            read_config(&c, home, xdg_data, out, depth + 1);
        }
        return;
    }
    let Ok(text) = std::fs::read_to_string(file) else {
        return;
    };
    let base = file.parent().unwrap_or(Path::new("/"));
    for (tag, attrs, value) in elements(&text) {
        let value = unescape(value.trim());
        let path = if let Some(rest) = value.strip_prefix('~') {
            match home {
                Some(h) if rest.is_empty() || rest.starts_with('/') => {
                    PathBuf::from(format!("{h}{rest}"))
                }
                _ => continue,
            }
        } else if attrs.contains("prefix=\"xdg\"") {
            match xdg_data {
                Some(x) => Path::new(x).join(&value),
                None => continue,
            }
        } else {
            base.join(&value)
        };
        match tag {
            "dir" => {
                if !out.contains(&path) {
                    out.push(path);
                }
            }
            _ => read_config(&path, home, xdg_data, out, depth + 1),
        }
    }
}

/// The `<dir>` and `<include>` elements of a configuration file: name,
/// attributes and text.
fn elements(text: &str) -> Vec<(&'static str, &str, &str)> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(i) = rest.find('<') {
        rest = &rest[i + 1..];
        if let Some(r) = rest.strip_prefix("!--") {
            rest = r.find("-->").map_or("", |j| &r[j + 3..]);
            continue;
        }
        let tag = match () {
            _ if rest.starts_with("dir") => "dir",
            _ if rest.starts_with("include") => "include",
            _ => continue,
        };
        let after = &rest[tag.len()..];
        if !after.starts_with(['>', ' ', '\t', '\n']) {
            continue;
        }
        let Some(gt) = after.find('>') else { break };
        let attrs = &after[..gt];
        if attrs.ends_with('/') {
            continue;
        }
        let body = &after[gt + 1..];
        let Some(end) = body.find(&format!("</{tag}>")) else {
            break;
        };
        out.push((tag, attrs, &body[..end]));
        rest = &body[end..];
    }
    out
}

fn unescape(s: &str) -> String {
    s.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
}

// fontconfig is configured on Unix only.
#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn dirs_and_includes() {
        let dir = std::env::temp_dir().join(format!("retex-fc-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("conf.d")).unwrap();
        std::fs::write(
            dir.join("fonts.conf"),
            "<fontconfig>\n<!-- <dir>/commented</dir> -->\n<dir>/usr/share/fonts</dir>\n\
             <dir prefix=\"xdg\">fonts</dir>\n<dir>~/.fonts</dir>\n\
             <include ignore_missing=\"yes\">conf.d</include>\n<cachedir>/var/cache</cachedir>\n\
             </fontconfig>\n",
        )
        .unwrap();
        std::fs::write(
            dir.join("conf.d/10-a.conf"),
            "<fontconfig><dir>/opt/fonts</dir></fontconfig>",
        )
        .unwrap();
        std::fs::write(dir.join("conf.d/README"), "<dir>/not/read</dir>").unwrap();
        let mut out = Vec::new();
        read_config(
            &dir.join("fonts.conf"),
            Some("/home/u"),
            Some("/home/u/.local/share"),
            &mut out,
            0,
        );
        assert_eq!(
            out,
            [
                "/usr/share/fonts",
                "/home/u/.local/share/fonts",
                "/home/u/.fonts",
                "/opt/fonts"
            ]
            .map(PathBuf::from)
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
