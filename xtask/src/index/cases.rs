//! The cases of `cargo xtask index`, by set.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use crate::corpus;
use crate::util::{self, Result};

/// The sets and what they cover.
pub const SETS: &[(&str, &str)] = &[
    (
        "index-unit",
        "targeted cases by area (crates/retex-index/tests/data/cases.txt)",
    ),
    (
        "index-fuzz",
        "generated entries: keys, levels, encapsulators, ranges, page numbers, errors",
    ),
    (
        "index-styles",
        "every installed .ist style on rich.idx (and doc's styles on doc entries)",
    ),
    (
        "index-corpus",
        "the .idx and .glo files of corpus documents (compiled with lualatex)",
    ),
];

/// A case: input files and a makeindex command line.
pub struct Case {
    /// `SET/NAME`.
    pub id: String,
    /// Where the inputs come from, for people.
    pub provenance: String,
    /// The makeindex arguments.
    pub args: Vec<String>,
    /// The input files, by name in the run directory.
    pub files: BTreeMap<String, Vec<u8>>,
}

/// The unit cases' directory.
pub fn data_dir() -> PathBuf {
    util::workspace_root().join("crates/retex-index/tests/data")
}

/// A file of the TeX installation, found with kpsewhich.
pub fn kpsewhich(name: &str) -> Option<PathBuf> {
    let out = Command::new("kpsewhich").arg(name).output().ok()?;
    let p = String::from_utf8_lossy(&out.stdout).trim().to_owned();
    (!p.is_empty()).then(|| PathBuf::from(p))
}

/// The cases of the selected sets (`want` is matched against set names).
pub fn enumerate(want: &[String], layout: &super::Layout, jobs: usize) -> Result<Vec<Case>> {
    let selected = |set: &str| want.is_empty() || want.iter().any(|w| util::wildcard_match(w, set));
    let mut cases = Vec::new();
    if selected("index-unit") {
        cases.extend(unit()?);
    }
    if selected("index-fuzz") {
        cases.extend(fuzz(400));
    }
    if selected("index-styles") {
        cases.extend(styles()?);
    }
    if selected("index-corpus") {
        cases.extend(super::corpus_cases(layout, jobs)?);
    }
    Ok(cases)
}

/// Files a command line names: the inputs (with `.idx` added to a name
/// without one), their `.mst` and `.log` files, and the style (from the
/// data directory, else installed).
fn files_of(args: &[String], dir: &Path) -> BTreeMap<String, Vec<u8>> {
    let mut files = BTreeMap::new();
    let add = |name: &str, files: &mut BTreeMap<String, Vec<u8>>| {
        if let Ok(d) = std::fs::read(dir.join(name)) {
            files.insert(name.to_owned(), d);
            return true;
        }
        false
    };
    let mut i = 0;
    while i < args.len() {
        let a = &args[i];
        i += 1;
        if a == "-s" {
            if let Some(s) = args.get(i)
                && !add(s, &mut files)
                && let Some(p) = kpsewhich(s)
                && let Ok(d) = std::fs::read(p)
            {
                files.insert(s.clone(), d);
            }
            i += 1;
            continue;
        }
        if matches!(a.as_str(), "-o" | "-t" | "-p") {
            i += 1;
            continue;
        }
        if a.starts_with('-') {
            if let Some(s) = a.strip_prefix("-s") {
                add(s, &mut files);
            }
            continue;
        }
        add(a, &mut files);
        add(&format!("{a}.idx"), &mut files);
        let stem = a.strip_suffix(".idx").unwrap_or(a);
        add(&format!("{stem}.mst"), &mut files);
        add(&format!("{stem}.log"), &mut files);
    }
    files
}

fn unit() -> Result<Vec<Case>> {
    let dir = data_dir();
    let text = std::fs::read_to_string(dir.join("cases.txt"))
        .map_err(|e| format!("{}: {e}", dir.join("cases.txt").display()))?;
    let mut cases = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut words = line.split_whitespace().map(str::to_owned);
        let name = words.next().unwrap_or_default();
        let args: Vec<String> = words.collect();
        let files = files_of(&args, &dir);
        cases.push(Case {
            id: format!("index-unit/{name}"),
            provenance: "crates/retex-index/tests/data".into(),
            args,
            files,
        });
    }
    Ok(cases)
}

/// A small deterministic random generator (xorshift).
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }

    fn chance(&mut self, p: f64) -> bool {
        (self.next() % 1_000_000) as f64 / 1_000_000.0 < p
    }

    fn pick<'a>(&mut self, items: &[&'a str]) -> &'a str {
        items[self.below(items.len())]
    }
}

/// Generated cases: entries made of a vocabulary of keys and page numbers
/// that exercises the order, the levels, the encapsulators and ranges, and
/// (in half of the cases) malformed entries. Keys whose numbers collide
/// (`1` and `01`) and arabic page numbers that collide with letters on
/// makeindex's scale are left out: makeindex's handling of them is not
/// reproduced (see docs/manual/chapters/testing.tex).
fn fuzz(n: usize) -> Vec<Case> {
    const WORDS: &[&str] = &[
        "a", "b", "A", "B", "ab", "Ab", "alpha", "Alpha", "beta", "b a", "a b", "1", "2", "10",
        "x1", "1x", "-", "*", "\\alpha", "{x}", "$x$", "zeta", "z", "\u{e9}", " a", "a ", "~",
        "a-b", "\u{e4}",
    ];
    const WILD: &[&str] = &[
        "\"!",
        "\"@",
        "\"|",
        "\"\"",
        "\\\"a",
        "\"a",
        "a\"!b",
        "\\",
        "a{b}",
        "{",
        "}",
        "\x01",
        "\x7f",
        "a\tb",
        "  ",
        "0",
        "12345678901234567890",
    ];
    const PAGES: &[&str] = &[
        "1", "2", "3", "4", "5", "6", "7", "10", "11", "12", "i", "ii", "iii", "iv", "v", "x", "I",
        "II", "IV", "a", "b", "c", "A", "B", "C", "1-1", "1-2", "1-3", "2-1", "A-1", "A-2", "i-1",
    ];
    const WILD_PAGES: &[&str] = &[
        "", "x1", "1x", "-1", "1--2", "iiv", "ab", " 3", "3 ", "1 2", "{1}", "Z", "0",
    ];
    const ACTUALS: &[&str] = &["X", "{\\it x}", "A", "b", ""];
    const ENCAPS: &[(f64, &str)] = &[
        (0.15, "|textbf"),
        (0.05, "|see{x}"),
        (0.1, "|("),
        (0.1, "|)"),
        (0.05, "|(textbf"),
        (0.05, "|)textbf"),
    ];
    const JUNK: &[&str] = &[
        "junk",
        "\\indexentry{a}",
        "\\indexentry{a}{1} x",
        "{a}{1}",
        "\\indexentry {a} {1}",
        "\\indexentry{a}}{1}",
        "",
    ];
    let mut cases = Vec::new();
    for i in 0..n {
        let wild = i % 2 == 1;
        let mut r = Rng(0x9e37_79b9_7f4a_7c15 ^ (i as u64 + 1).wrapping_mul(0x2545_f491_4f6c_dd1d));
        for _ in 0..4 {
            r.next();
        }
        let count = [1, 2, 3, 5, 10, 20, 50][r.below(7)];
        let mut text = Vec::new();
        for _ in 0..count {
            if wild && r.chance(0.05) {
                text.extend_from_slice(r.pick(JUNK).as_bytes());
                text.push(b'\n');
                continue;
            }
            let levels = [1, 1, 1, 2, 2, 3, 4][r.below(if wild { 7 } else { 6 })];
            let mut key = Vec::new();
            for l in 0..levels {
                if l > 0 {
                    key.push(b'!');
                }
                let w = if wild && r.chance(0.3) {
                    r.pick(WILD)
                } else {
                    r.pick(WORDS)
                };
                key.extend_from_slice(w.as_bytes());
                if r.chance(0.2) {
                    key.push(b'@');
                    key.extend_from_slice(r.pick(ACTUALS).as_bytes());
                }
            }
            let mut p = r.next() % 1_000_000;
            for (chance, e) in ENCAPS {
                let c = (chance * 1_000_000.0) as u64;
                if p < c {
                    key.extend_from_slice(e.as_bytes());
                    break;
                }
                p -= c;
            }
            let page = if wild && r.chance(0.2) {
                r.pick(WILD_PAGES)
            } else {
                r.pick(PAGES)
            };
            text.extend_from_slice(b"\\indexentry{");
            text.extend_from_slice(&key);
            text.extend_from_slice(b"}{");
            text.extend_from_slice(page.as_bytes());
            text.extend_from_slice(b"}\n");
        }
        let mut args = Vec::new();
        if r.chance(0.15) {
            args.push("-r".to_owned());
        }
        if r.chance(0.1) {
            args.push("-c".to_owned());
        }
        let mut files = BTreeMap::new();
        // A third of the cases with a style that sets every output string
        // apart.
        const STYLES: &[&str] = &[
            "out-items.ist",
            "out-headings.ist",
            "out-encap.ist",
            "out-wrap.ist",
            "out-suffix-all.ist",
        ];
        if i % 3 == 2 {
            let style = STYLES[(i / 3) % STYLES.len()];
            if let Ok(d) = std::fs::read(data_dir().join(style)) {
                files.insert(style.to_owned(), d);
                args.push("-s".to_owned());
                args.push(style.to_owned());
            }
        }
        args.push("f.idx".to_owned());
        files.insert("f.idx".to_owned(), text);
        cases.push(Case {
            id: format!("index-fuzz/{}{i:03}", if wild { "wild" } else { "basic" }),
            provenance: "generated".into(),
            args,
            files,
        });
    }
    cases
}

/// Every installed style on `rich.idx`; doc's styles also on doc's
/// entries.
fn styles() -> Result<Vec<Case>> {
    let dir = data_dir();
    let rich = std::fs::read(dir.join("rich.idx")).map_err(|e| format!("rich.idx: {e}"))?;
    let doc = std::fs::read(dir.join("doc.idx")).map_err(|e| format!("doc.idx: {e}"))?;
    let glo = std::fs::read(dir.join("doc.glo")).map_err(|e| format!("doc.glo: {e}"))?;
    let mut styles = Vec::new();
    for var in ["TEXMFDIST", "TEXMFLOCAL"] {
        let out = Command::new("kpsewhich")
            .arg(format!("-var-value={var}"))
            .output()
            .map_err(|e| format!("kpsewhich: {e}"))?;
        let root = PathBuf::from(String::from_utf8_lossy(&out.stdout).trim());
        walk(&root.join("makeindex"), &mut styles);
        walk(&root.join("tex"), &mut styles);
    }
    styles.sort();
    styles.dedup_by(|a, b| a.file_name() == b.file_name());
    let mut cases = Vec::new();
    for path in styles {
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let Ok(data) = std::fs::read(&path) else {
            continue;
        };
        let stem = name.trim_end_matches(".ist");
        let mut runs = vec![("rich", "rich.idx", rich.clone())];
        if name == "gind.ist" {
            runs.push(("doc", "doc.idx", doc.clone()));
        }
        if name == "gglo.ist" {
            runs.push(("doc", "doc.glo", glo.clone()));
        }
        for (what, input, contents) in runs {
            let mut files = BTreeMap::new();
            files.insert(name.clone(), data.clone());
            files.insert(input.to_owned(), contents);
            cases.push(Case {
                id: format!("index-styles/{stem}-{what}"),
                provenance: path.display().to_string(),
                args: vec!["-s".into(), name.clone(), input.into()],
                files,
            });
        }
    }
    Ok(cases)
}

fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for e in entries.flatten() {
        let p = e.path();
        if p.is_dir() {
            walk(&p, out);
        } else if p.extension().is_some_and(|x| x == "ist") {
            out.push(p);
        }
    }
}

/// The time limit of a document's compilation.
pub const COMPILE_TIMEOUT: Duration = Duration::from_secs(600);

/// The corpus entries whose documents make an index or a change history.
pub fn corpus_entries() -> Result<Vec<(corpus::Entry, PathBuf)>> {
    let mut out = Vec::new();
    for e in corpus::manifest_entries()? {
        if e.exclude.is_some() {
            continue;
        }
        let wanted = ["makeidx", "imakeidx", "dtx", "ltxdoc", "l3doc"];
        if !e.tags.iter().any(|t| wanted.contains(&t.as_str())) {
            continue;
        }
        let Some(dir) = corpus::entry_dir(&e) else {
            continue;
        };
        out.push((e, dir));
    }
    Ok(out)
}
