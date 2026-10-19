//! Differential tests: run `retex -ini` on the fixtures in
//! `crates/retex-engine/tests/ini/` and compare the log, the terminal output
//! and the DVI file (when there is a `<name>.dvi.expected`) with what LuaTeX
//! produced (`tools/gen-ini-expected.sh`).
//!
//! Fixtures in [`MUST_PASS`] must match exactly; the others are reported
//! so that progress is visible, but do not fail the test.

use std::path::{Path, PathBuf};
use std::process::Command;

/// Fixtures that must reproduce LuaTeX's output exactly.
const MUST_PASS: &[&str] = &[
    "lua-filter-nil",
    "lua-linebreak",
    "glyph-yoffset-box",
    "font-not-loadable",
    "math-left-missing-right",
    "lua-linebreak-filter",
    "lua-paragraph-groupcodes",
    "lua-vpack-glyph",
    "lua-print-input-levels",
    "lua-pagebuilder-glyph",
    "lua-filter-empty-list",
    "lua-pack-quality",
    "lua-pack-quality-rule",
    "lua-node-arguments",
    "lua-skip-register-number",
    "lua-filter-token",
    "lua-buildpage-filter",
    "lua-put-next-fatal",
    "lua-direct-impossible",
    "pdf-refobj-missing",
    "lua-align-filters",
    "lua-node-passes",
    "lua-node-passes-par",
    "lua-mlist-glyph",
    "lua-node-pass-head",
    "lua-parbuilder-weird",
    "lua-shipout",
    "lua-shipout-void",
    "fatal-after-page",
    "lua-tex-functions",
    "lua-tex-getmark",
    "lua-tex-lists-fatal",
    "pdf-image-page-missing",
    "lua-prelinebreak-empty",
    "pdf-xformname",
    "pdf-xformname-unknown",
    "lua-style-node",
    "lua-inputlineno",
    "lua-cprint-tokens",
    "newlinechar-restore",
    "align-protected",
    "basics",
    "box-bdir",
    "hyphenationmin",
    "ignoreprimitiveerror",
    "input-level-string",
    "pdf-whatsit-attrs",
    "lua-attr-lists",
    "linebreak-attrs",
    "resource-attrs",
    "lua-set-attribute",
    "boxres",
    "context-ctrl-chars",
    "csnames",
    "dirs-boxdefault",
    "dirs-boxes",
    "dirs-groups",
    "dirs-hmode",
    "dirs-inside-boxes",
    "dirs-lines",
    "dirs-math",
    "dirs-nesting",
    "dirs-trace",
    "dirs-trace-groups",
    "dvi-boxes",
    "dvi-fonts",
    "dvi-glue",
    "dvi-leaders",
    "dvi-luafonts",
    "dvi-para",
    "emptypar",
    "errors",
    "etex",
    "everyeof",
    "exhyphen",
    "expansion",
    "expansion-rounding",
    "expandglyphs",
    "firstpass",
    "fontdimen-grow",
    "hyph-word-context",
    "images",
    "lostchars",
    "lua-errors",
    "invalid-utf8",
    "lua-hashes",
    "lua-require-shebang",
    "lua-runtoks",
    "luadef",
    "glyph-info",
    "luapar",
    "luatex",
    "luatokens",
    "macros",
    "math-accents",
    "math-accent-center",
    "math-callback",
    "math-display",
    "math-fraction-style",
    "math-lists",
    "math-params",
    "math-typeset",
    "mathchardef-unicode",
    "mathcodes",
    "openout",
    "partokencontext",
    "pdf-mapfile",
    "pdf-refobj-show",
    "pdfext-dvi",
    "pdflib",
    "protrusion",
    "random",
    "read-terminal",
    "resource-index",
    "runaway",
    "scantext",
    "scantokens-trace",
    "showbox-wrap",
    "tagcode",
    "texio",
    "token-scan-argument",
    "tracing",
    "ts-align",
    "ts-boxes",
    "ts-boundary",
    "ts-errors",
    "ts-hyph",
    "ts-ligkern",
    "ts-page",
    "ts-para",
    "umath-style",
    "writes",
    "xform-tracing",
];

fn fixtures_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../retex-engine/tests/ini")
}

/// What a run produced: log and terminal output without their banner
/// lines, and the DVI file, if any.
struct Output {
    log: String,
    term: String,
    dvi: Option<Vec<u8>>,
}

/// Runs retex on fixture `name`.
fn run(name: &str) -> Output {
    let dir = std::env::temp_dir().join(format!("retex-ini-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::copy(
        fixtures_dir().join(format!("{name}.tex")),
        dir.join(format!("{name}.tex")),
    )
    .unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_retex"))
        .args(["-ini", "-interaction=nonstopmode", &format!("{name}.tex")])
        .current_dir(&dir)
        // The environment of tools/gen-ini-expected.sh.
        .env("TZ", "UTC")
        .env("SOURCE_DATE_EPOCH", "0")
        .env("FORCE_SOURCE_DATE", "1")
        .output()
        .unwrap();
    // Logs may hold invalid UTF-8 (the invalid-utf8 fixture).
    let log = std::fs::read(dir.join(format!("{name}.log")))
        .map(|b| String::from_utf8_lossy(&b).into_owned())
        .unwrap_or_default();
    let term = String::from_utf8_lossy(&out.stdout).into_owned();
    let dvi = std::fs::read(dir.join(format!("{name}.dvi"))).ok();
    let _ = std::fs::remove_dir_all(&dir);
    let strip = |s: &str| {
        s.split_once('\n')
            .map(|(_, r)| r.to_owned())
            .unwrap_or_default()
    };
    Output {
        log: strip(&log),
        term: strip(&term),
        dvi,
    }
}

/// Compares DVI files: the offset of the first differing byte.
fn dvi_diff(expected: Option<&[u8]>, got: Option<&[u8]>) -> Option<String> {
    match (expected, got) {
        (None, None) => None,
        (Some(_), None) => Some("dvi: no DVI file written".to_owned()),
        (None, Some(_)) => Some("dvi: unexpected DVI file".to_owned()),
        (Some(e), Some(g)) => {
            let at = e.iter().zip(g).position(|(a, b)| a != b);
            match at {
                None if e.len() == g.len() => None,
                None => Some(format!("dvi: length {} instead of {}", g.len(), e.len())),
                Some(i) => Some(format!("dvi: byte {i} is {} instead of {}", g[i], e[i])),
            }
        }
    }
}

/// A short report of the first differing line.
fn first_diff(expected: &str, got: &str) -> Option<String> {
    let e: Vec<&str> = expected.lines().collect();
    let g: Vec<&str> = got.lines().collect();
    for i in 0..e.len().max(g.len()) {
        let (a, b) = (e.get(i), g.get(i));
        if a != b {
            return Some(format!(
                "line {}:\n  expected: {:?}\n  got:      {:?}",
                i + 1,
                a.unwrap_or(&"<eof>"),
                b.unwrap_or(&"<eof>")
            ));
        }
    }
    None
}

#[test]
fn ini_fixtures_match_luatex() {
    let mut names: Vec<String> = std::fs::read_dir(fixtures_dir())
        .unwrap()
        .filter_map(|e| {
            let p = e.ok()?.path();
            if p.extension()? != "tex" {
                return None;
            }
            Some(p.file_stem()?.to_string_lossy().into_owned())
        })
        .collect();
    names.sort();
    let mut failures = Vec::new();
    for name in &names {
        let out = run(name);
        let exp_log = String::from_utf8_lossy(
            &std::fs::read(fixtures_dir().join(format!("{name}.log.expected"))).unwrap(),
        )
        .into_owned();
        let exp_term = String::from_utf8_lossy(
            &std::fs::read(fixtures_dir().join(format!("{name}.term.expected"))).unwrap(),
        )
        .into_owned();
        let exp_dvi = std::fs::read(fixtures_dir().join(format!("{name}.dvi.expected"))).ok();
        let d = first_diff(&exp_log, &out.log)
            .map(|d| format!("log {d}"))
            .or_else(|| first_diff(&exp_term, &out.term).map(|d| format!("terminal {d}")))
            .or_else(|| dvi_diff(exp_dvi.as_deref(), out.dvi.as_deref()));
        match d {
            None => eprintln!("PASS {name}"),
            Some(d) => {
                eprintln!("FAIL {name}: {d}");
                if MUST_PASS.contains(&name.as_str()) {
                    failures.push(name.clone());
                }
            }
        }
    }
    assert!(failures.is_empty(), "fixtures regressed: {failures:?}");
}
