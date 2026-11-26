//! Log normalization for the oracle.
//!
//! LuaTeX breaks log lines at `max_print_line` (79) bytes; lines written from
//! Lua (`texio`) are observed to break one byte later, at 80. The
//! normalizer first rejoins those physical lines into logical ones, so that a
//! path of a different length does not shift every later line break, then
//! removes what legitimately differs between two runs of the same input:
//!
//! * the banner line (engine version, format name and date, run date);
//! * absolute paths of the TeX trees, the home directory and the run's
//!   working directory;
//! * luaotfload's cache and font-name database messages;
//! * the memory and PDF statistics at the end of the run, and the PDF size;
//! * memory addresses (`0x55d1...`).

use std::path::Path;
use std::process::Command;

use regex::Regex;

/// Normalization context: path prefixes to replace by placeholders.
pub struct Normalizer {
    /// `(prefix, placeholder)`, longest prefix first.
    prefixes: Vec<(String, String)>,
    max_print_line: usize,
    addr: Regex,
    luaotfload: Regex,
    output_written: Regex,
    /// The trees of retex's bundles of TeX Live packages, extracted in a
    /// cache (`…/bundle/<16 hex digits>/texmf-dist`): `<TEXMFDIST>` and
    /// `<TEXMFSYSVAR>`, as the reference's TeX Live trees.
    bundle: Regex,
}

impl Normalizer {
    /// Builds a normalizer from the TeX trees reported by `kpsewhich`.
    pub fn from_environment() -> Self {
        let mut prefixes = Vec::new();
        for var in [
            "TEXMFDIST",
            "TEXMFMAIN",
            "TEXMFLOCAL",
            "TEXMFSYSVAR",
            "TEXMFSYSCONFIG",
            "TEXMFVAR",
            "TEXMFCONFIG",
            "TEXMFHOME",
            "TEXMFCACHE",
        ] {
            if let Some(v) = kpse_var(var) {
                for dir in v.split([',', ':', ';']) {
                    let dir = dir.trim_matches(['{', '}', '!']).trim_end_matches('/');
                    if dir.starts_with('/') && dir.len() > 1 {
                        prefixes.push((dir.to_string(), format!("<{var}>")));
                    }
                }
            }
        }
        // Debian keeps fonts and maps in trees that are not among the
        // variables above.
        for dir in ["/usr/share/texmf", "/usr/share/texlive", "/var/lib/texmf"] {
            prefixes.push((dir.to_string(), "<TEXMF>".to_string()));
        }
        if let Some(home) = std::env::var_os("HOME") {
            let home = home.to_string_lossy().trim_end_matches('/').to_string();
            if home.len() > 1 {
                prefixes.push((home, "<HOME>".to_string()));
            }
        }
        Self::with_prefixes(prefixes)
    }

    /// Builds a normalizer with explicit path prefixes.
    pub fn with_prefixes(mut prefixes: Vec<(String, String)>) -> Self {
        prefixes.sort_by_key(|(p, _)| std::cmp::Reverse(p.len()));
        prefixes.dedup_by(|a, b| a.0 == b.0);
        let max_print_line = std::env::var("max_print_line")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(79);
        Normalizer {
            prefixes,
            max_print_line,
            addr: Regex::new(r"0x[0-9a-fA-F]{6,}").expect("valid regex"),
            luaotfload: Regex::new(r"^luaotfload \| (conf|db|cache) ?: .*?(\)*)$")
                .expect("valid regex"),
            output_written: Regex::new(r"^(Output written on .*\(\d+ pages?), \d+ bytes\)\.$")
                .expect("valid regex"),
            bundle: Regex::new(r"/[^ ()\x22]*/bundle/[0-9a-f]{16}/texmf-(dist|var)")
                .expect("valid regex"),
        }
    }

    /// Normalizes a log produced in `workdir` into logical lines.
    pub fn normalize(&self, log: &str, workdir: &Path) -> Vec<String> {
        let mut lines = self.unwrap_lines(log);
        let workdir = workdir.to_string_lossy().trim_end_matches('/').to_string();
        let mut out = Vec::with_capacity(lines.len());
        let mut skipping_stats = false;
        for (i, line) in lines.iter_mut().enumerate() {
            if i == 0 && line.starts_with("This is ") {
                out.push("This is <banner>".to_string());
                continue;
            }
            if line.starts_with("Here is how much of ") || line.starts_with("PDF statistics:") {
                let head = if line.starts_with("PDF") {
                    "PDF statistics:"
                } else {
                    line.trim_end()
                };
                out.push(format!("{head} <statistics>"));
                skipping_stats = true;
                continue;
            }
            if skipping_stats {
                if line.starts_with(' ') {
                    // A statistics line of exactly `max_print_line` bytes
                    // was joined with the list of font files after it.
                    match line.find(['<', '{']) {
                        Some(at) => *line = line.split_off(at),
                        None => continue,
                    }
                }
                skipping_stats = false;
            }
            let mut l = line.replace(&workdir, "<workdir>");
            for (prefix, placeholder) in &self.prefixes {
                if l.contains(prefix.as_str()) {
                    l = l.replace(prefix.as_str(), placeholder);
                }
            }
            if l.contains("/bundle/") {
                l = self
                    .bundle
                    .replace_all(&l, |c: &regex::Captures| {
                        if &c[1] == "dist" {
                            "<TEXMFDIST>"
                        } else {
                            "<TEXMFSYSVAR>"
                        }
                    })
                    .into_owned();
            }
            if let Some(c) = self.luaotfload.captures(&l) {
                l = format!("luaotfload | {} : <cache message>{}", &c[1], &c[2]);
            }
            if let Some(c) = self.output_written.captures(&l) {
                l = format!("{}, <size> bytes).", &c[1]);
            }
            let l = self.addr.replace_all(&l, "0x<addr>").into_owned();
            out.push(l);
        }
        out
    }

    /// Joins physical lines that were broken at `max_print_line` or
    /// `max_print_line + 1` bytes. A line that happens to have exactly that
    /// length is joined in both logs alike, so comparisons are unaffected.
    fn unwrap_lines(&self, log: &str) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        let mut continued = false;
        for raw in log.split('\n') {
            let raw = raw.strip_suffix('\r').unwrap_or(raw);
            if continued {
                out.last_mut().expect("continued line").push_str(raw);
            } else {
                out.push(raw.to_string());
            }
            continued = raw.len() == self.max_print_line || raw.len() == self.max_print_line + 1;
        }
        while out.last().is_some_and(String::is_empty) {
            out.pop();
        }
        out
    }
}

fn kpse_var(var: &str) -> Option<String> {
    let out = Command::new("kpsewhich")
        .arg(format!("-var-value={var}"))
        .output()
        .ok()?;
    let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
    (!s.is_empty()).then_some(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn norm() -> Normalizer {
        Normalizer::with_prefixes(vec![(
            "/usr/share/texlive/texmf-dist".into(),
            "<TEXMFDIST>".into(),
        )])
    }

    #[test]
    fn rejoins_and_replaces_paths() {
        let log = "This is LuaHBTeX, Version 1.22.0  14 NOV 2023 23:13\n\
                   Inserting `tracingstacklevels' in `input_level_string'. (/usr/share/texlive/tex\n\
                   mf-dist/tex/latex/base/article.cls\n\
                   (/tmp/w/x.tex)\n";
        let lines = norm().normalize(log, Path::new("/tmp/w"));
        assert_eq!(
            lines,
            vec![
                "This is <banner>",
                "Inserting `tracingstacklevels' in `input_level_string'. (<TEXMFDIST>/tex/latex/base/article.cls",
                "(<workdir>/x.tex)",
            ]
        );
    }

    #[test]
    fn drops_statistics() {
        let log = "x\nHere is how much of LuaTeX's memory you used:\n 433 strings out of 476076\n\
                   </f.otf>\nOutput written on m0.pdf (1 page, 3280 bytes).\n\n\
                   PDF statistics: 15 PDF objects out of 1000 (max. 8388607)\n 8 compressed objects\n";
        let lines = norm().normalize(log, Path::new("/tmp/w"));
        assert_eq!(
            lines,
            vec![
                "x",
                "Here is how much of LuaTeX's memory you used: <statistics>",
                "</f.otf>",
                "Output written on m0.pdf (1 page, <size> bytes).",
                "",
                "PDF statistics: <statistics>",
            ]
        );
    }

    #[test]
    fn font_list_after_a_full_statistics_line() {
        let stack = format!(" {:<78}", "35i,5n stack positions out of 10000i,1000n");
        let log =
            format!("Here is how much of LuaTeX's memory you used:\n{stack}\n</f.otf>\nOutput\n");
        let lines = norm().normalize(&log, Path::new("/tmp/w"));
        assert_eq!(lines[1..], ["</f.otf>", "Output"]);
    }

    #[test]
    fn luaotfload_cache_lines() {
        let log = "a\nluaotfload | db : Font names database loaded from /x/names.luc.gz)\n";
        let lines = norm().normalize(log, Path::new("/tmp/w"));
        assert_eq!(lines[1], "luaotfload | db : <cache message>)");
    }
}
