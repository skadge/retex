//! The test cases: where they come from (the sets) and their inputs.
//!
//! A case is a run of one tool on one job: the `.aux` file of a BibTeX
//! run, or the `.tex` file whose LaTeX run writes the `.bcf` file of a
//! biber run. Enumerating the cases only reads files and asks kpsewhich;
//! `prepare` materializes them (see [`super::prepare`]).

use std::collections::{BTreeSet, HashMap};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;

use regex::Regex;

use crate::corpus;
use crate::util::{self, Result};

/// The program a case runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    /// BibTeX (`bibtex JOB`, reading `JOB.aux`).
    Bibtex,
    /// biber (`biber JOB`, reading `JOB.bcf`).
    Biber,
}

impl Tool {
    /// The program's name.
    pub fn name(self) -> &'static str {
        match self {
            Tool::Bibtex => "bibtex",
            Tool::Biber => "biber",
        }
    }

    /// Parses a program name.
    pub fn parse(s: &str) -> Result<Tool> {
        match s {
            "bibtex" => Ok(Tool::Bibtex),
            "biber" => Ok(Tool::Biber),
            _ => Err(format!("unknown tool `{s}` (bibtex or biber)")),
        }
    }
}

/// The contents of an input file.
#[derive(Clone, Debug)]
pub enum Input {
    /// A file on disk.
    File(PathBuf),
    /// A gzip-compressed file on disk.
    Gz(PathBuf),
    /// Generated contents.
    Text(Vec<u8>),
}

impl Input {
    /// Reads the contents.
    pub fn read(&self) -> Result<Vec<u8>> {
        match self {
            Input::File(p) => fs::read(p).map_err(|e| format!("{}: {e}", p.display())),
            Input::Gz(p) => {
                let out = Command::new("gzip")
                    .arg("-dc")
                    .arg(p)
                    .output()
                    .map_err(|e| format!("cannot run gzip: {e}"))?;
                if !out.status.success() {
                    return Err(format!("{}: gzip failed", p.display()));
                }
                Ok(out.stdout)
            }
            Input::Text(t) => Ok(t.clone()),
        }
    }
}

/// A case before preparation.
#[derive(Clone, Debug)]
pub struct Def {
    /// `SET/NAME`, unique.
    pub id: String,
    /// The program.
    pub tool: Tool,
    /// The job name (`JOB.aux`, `JOB.tex`).
    pub job: String,
    /// Options for the program, before the job name.
    pub args: Vec<String>,
    /// The input files by their path relative to the run's directory.
    pub files: Vec<(String, Input)>,
    /// Whether `JOB.tex` is compiled with lualatex to produce `JOB.bcf`
    /// (biber cases).
    pub latex: bool,
    /// Where the inputs come from, for people.
    pub provenance: String,
}

/// The sets, in order, with what they cover.
pub const SETS: &[(&str, &str)] = &[
    (
        "bibtex-unit",
        "BibTeX: targeted cases (crates/retex-bib/tests/data/bibtex)",
    ),
    (
        "bibtex-styles",
        "BibTeX: every installed .bst file on three databases",
    ),
    (
        "bibtex-corpus",
        "BibTeX: the databases and styles of corpus documents",
    ),
    (
        "biber-unit",
        "biber: targeted cases (crates/retex-bib/tests/data/biber)",
    ),
    ("biber-examples", "biber: the example documents of biblatex"),
    (
        "biber-sweep",
        "biber: biblatex options on biblatex-examples.bib",
    ),
];

/// The committed test data.
pub fn data_dir() -> PathBuf {
    util::workspace_root().join("crates/retex-bib/tests/data")
}

/// Enumerates the cases of the given sets (all if empty).
pub fn enumerate(sets: &[String]) -> Result<Vec<Def>> {
    let want = |s: &str| sets.is_empty() || sets.iter().any(|p| util::wildcard_match(p, s));
    let mut defs = Vec::new();
    let kpse = Kpse::default();
    if want("bibtex-unit") {
        defs.extend(bibtex_unit(&kpse)?);
    }
    if want("bibtex-styles") {
        defs.extend(bibtex_styles(&kpse)?);
    }
    if want("bibtex-corpus") {
        defs.extend(bibtex_corpus(&kpse)?);
    }
    if want("biber-unit") {
        defs.extend(biber_unit()?);
    }
    if want("biber-examples") {
        defs.extend(biber_examples(&kpse)?);
    }
    if want("biber-sweep") {
        defs.extend(biber_sweep());
    }
    Ok(defs)
}

/// kpsewhich lookups, remembered.
#[derive(Default)]
pub struct Kpse {
    memo: Mutex<HashMap<String, Option<PathBuf>>>,
}

impl Kpse {
    /// The installed file of that name.
    pub fn find(&self, name: &str) -> Option<PathBuf> {
        if let Some(p) = self.memo.lock().expect("memo").get(name) {
            return p.clone();
        }
        let p = Command::new("kpsewhich")
            .arg(name)
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| PathBuf::from(String::from_utf8_lossy(&o.stdout).trim()))
            .filter(|p| p.is_file());
        self.memo
            .lock()
            .expect("memo")
            .insert(name.to_owned(), p.clone());
        p
    }

    /// The value of a kpathsea variable.
    pub fn var(&self, name: &str) -> Option<String> {
        Command::new("kpsewhich")
            .arg(format!("-var-value={name}"))
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned())
            .filter(|s| !s.is_empty())
    }
}

/// The text of an `.aux` file: a style, citations, databases.
pub fn aux_text(style: &str, cites: &[String], bibs: &[String]) -> Vec<u8> {
    let mut s = String::from("\\relax\n");
    s.push_str(&format!("\\bibstyle{{{style}}}\n"));
    for c in cites {
        s.push_str(&format!("\\citation{{{c}}}\n"));
    }
    s.push_str(&format!("\\bibdata{{{}}}\n", bibs.join(",")));
    s.into_bytes()
}

/// Looks for `NAME.EXT` in `dir`, then installed; `name` may already end
/// in `.EXT`.
fn resolve(dir: &Path, name: &str, ext: &str, kpse: &Kpse) -> Option<(String, PathBuf)> {
    let file = if name.ends_with(&format!(".{ext}")) {
        name.to_owned()
    } else {
        format!("{name}.{ext}")
    };
    let local = dir.join(&file);
    if local.is_file() {
        return Some((file, local));
    }
    // kpathsea falls back to a case-insensitive match (IEEETran.bst finds
    // IEEEtran.bst): the local file keeps its own name.
    let (sub, base) = match file.rsplit_once('/') {
        Some((s, b)) => (dir.join(s), b.to_owned()),
        None => (dir.to_path_buf(), file.clone()),
    };
    let folded = fs::read_dir(&sub)
        .into_iter()
        .flatten()
        .flatten()
        .find(|e| {
            e.file_name().to_string_lossy().to_lowercase() == base.to_lowercase()
                && e.path().is_file()
        });
    if let Some(e) = folded {
        let name = e.file_name().to_string_lossy().into_owned();
        let rel = match file.rsplit_once('/') {
            Some((s, _)) => format!("{s}/{name}"),
            None => name,
        };
        return Some((rel, e.path()));
    }
    kpse.find(&file).map(|p| (file, p))
}

/// A line of `cases.txt`.
#[derive(Debug, PartialEq)]
pub struct Spec {
    pub name: String,
    pub style: String,
    pub bibs: Vec<String>,
    pub cites: Vec<String>,
    pub options: Vec<String>,
}

/// Parses `cases.txt`.
pub fn parse_specs(text: &str) -> Result<Vec<Spec>> {
    let mut out = Vec::new();
    for (i, line) in text.lines().enumerate() {
        let line = line.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        let words: Vec<&str> = line.split_whitespace().collect();
        if words.len() < 4 {
            return Err(format!(
                "cases.txt:{}: expected NAME STYLE BIBS CITATIONS [OPTIONS]",
                i + 1
            ));
        }
        let list = |s: &str| s.split(',').map(str::to_owned).collect::<Vec<_>>();
        out.push(Spec {
            name: words[0].to_owned(),
            style: words[1].to_owned(),
            bibs: list(words[2]),
            cites: list(words[3]),
            options: words[4..].iter().map(|s| (*s).to_owned()).collect(),
        });
    }
    Ok(out)
}

/// The `\bibstyle` and `\bibdata` arguments, and the `\@input` files, of
/// an `.aux` file.
fn aux_references(text: &str) -> (Vec<String>, Vec<String>, Vec<String>) {
    let arg = |cmd: &str| -> Vec<String> {
        let re = Regex::new(&format!(r"\\{cmd}\{{([^}}]*)\}}")).expect("regex");
        re.captures_iter(text)
            .flat_map(|c| {
                c[1].split(',')
                    .map(|s| s.trim().to_owned())
                    .collect::<Vec<_>>()
            })
            .filter(|s| !s.is_empty())
            .collect()
    };
    (arg("bibstyle"), arg("bibdata"), arg("@input"))
}

fn bibtex_unit(kpse: &Kpse) -> Result<Vec<Def>> {
    let dir = data_dir().join("bibtex");
    let (bib_dir, bst_dir) = (dir.join("bib"), dir.join("bst"));
    let text = fs::read_to_string(dir.join("cases.txt")).map_err(|e| format!("cases.txt: {e}"))?;
    let mut defs = Vec::new();
    // Inputs that are not found are left out on purpose (a missing
    // database or style is a case of its own).
    let add_inputs = |files: &mut Vec<(String, Input)>, styles: &[String], bibs: &[String]| {
        for s in styles {
            if let Some((f, p)) = resolve(&bst_dir, s, "bst", kpse) {
                files.push((f, Input::File(p)));
            }
        }
        for b in bibs {
            if let Some((f, p)) = resolve(&bib_dir, b, "bib", kpse) {
                files.push((f, Input::File(p)));
            }
        }
    };
    for spec in parse_specs(&text)? {
        let mut files = vec![(
            format!("{}.aux", spec.name),
            Input::Text(aux_text(&spec.style, &spec.cites, &spec.bibs)),
        )];
        add_inputs(&mut files, std::slice::from_ref(&spec.style), &spec.bibs);
        dedup_files(&mut files);
        defs.push(Def {
            id: format!("bibtex-unit/{}", spec.name),
            tool: Tool::Bibtex,
            job: spec.name.clone(),
            args: spec.options.clone(),
            files,
            latex: false,
            provenance: "cases.txt (retex test data, CC0)".into(),
        });
    }
    let aux_dir = dir.join("aux");
    let includes: Vec<PathBuf> = sorted_files(&aux_dir.join("include"));
    for aux in sorted_files(&aux_dir) {
        let Some(job) = aux
            .file_name()
            .and_then(|n| n.to_str())
            .and_then(|n| n.strip_suffix(".aux"))
        else {
            continue;
        };
        let text = fs::read_to_string(&aux).map_err(|e| format!("{}: {e}", aux.display()))?;
        let mut files = vec![(format!("{job}.aux"), Input::File(aux.clone()))];
        let (styles, mut bibs, inputs) = aux_references(&text);
        for inc in &includes {
            let name = inc.file_name().and_then(|n| n.to_str()).unwrap_or("");
            if inputs.iter().any(|i| i == name) {
                let t = fs::read_to_string(inc).map_err(|e| e.to_string())?;
                bibs.extend(aux_references(&t).1);
                files.push((name.to_owned(), Input::File(inc.clone())));
            }
        }
        add_inputs(&mut files, &styles, &bibs);
        dedup_files(&mut files);
        defs.push(Def {
            id: format!("bibtex-unit/{job}"),
            tool: Tool::Bibtex,
            job: job.to_owned(),
            args: Vec::new(),
            files,
            latex: false,
            provenance: "aux/ (retex test data, CC0)".into(),
        });
    }
    Ok(defs)
}

fn dedup_files(files: &mut Vec<(String, Input)>) {
    let mut seen = BTreeSet::new();
    files.retain(|(n, _)| seen.insert(n.clone()));
}

fn sorted_files(dir: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_file())
        .collect();
    v.sort();
    v
}

fn walk(dir: &Path, ext: &str, out: &mut Vec<PathBuf>) {
    for e in fs::read_dir(dir).into_iter().flatten().flatten() {
        let p = e.path();
        if p.is_dir() {
            walk(&p, ext, out);
        } else if p.extension().is_some_and(|x| x == ext) {
            out.push(p);
        }
    }
}

/// Databases of the style sweep: (name, file).
fn sweep_databases(kpse: &Kpse) -> Vec<(String, PathBuf)> {
    let mut v = Vec::new();
    if let Some(p) = kpse.find("xampl.bib") {
        v.push(("xampl".to_owned(), p));
    }
    v.push(("rich".to_owned(), data_dir().join("bibtex/bib/rich.bib")));
    if let Some(p) = kpse.find("biblatex-examples.bib") {
        v.push(("biblatex-examples".to_owned(), p));
    }
    v
}

fn bibtex_styles(kpse: &Kpse) -> Result<Vec<Def>> {
    let dist = kpse
        .var("TEXMFDIST")
        .ok_or("kpsewhich does not know TEXMFDIST")?;
    let mut styles = Vec::new();
    walk(&Path::new(&dist).join("bibtex/bst"), "bst", &mut styles);
    styles.sort();
    let mut seen = BTreeSet::new();
    styles.retain(|p| seen.insert(p.file_name().map(|n| n.to_owned())));
    let mut defs = Vec::new();
    for (bib, bib_path) in sweep_databases(kpse) {
        for bst in &styles {
            let style = bst
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("")
                .to_owned();
            let job = "sweep".to_owned();
            defs.push(Def {
                id: format!("bibtex-styles/{bib}/{style}"),
                tool: Tool::Bibtex,
                job: job.clone(),
                args: Vec::new(),
                files: vec![
                    (
                        format!("{job}.aux"),
                        Input::Text(aux_text(&style, &["*".into()], std::slice::from_ref(&bib))),
                    ),
                    (format!("{style}.bst"), Input::File(bst.clone())),
                    (format!("{bib}.bib"), Input::File(bib_path.clone())),
                ],
                latex: false,
                provenance: format!("{} on {}", bst.display(), bib_path.display()),
            });
        }
    }
    Ok(defs)
}

/// Reads a document's sources from its main file, following `\input` and
/// `\include` of local files, with comments removed.
fn document_text(main: &Path) -> String {
    fn strip_comments(s: &str) -> String {
        let mut out = String::new();
        for line in s.lines() {
            let mut prev_backslash = false;
            let mut end = line.len();
            for (i, c) in line.char_indices() {
                if c == '%' && !prev_backslash {
                    end = i;
                    break;
                }
                prev_backslash = c == '\\' && !prev_backslash;
            }
            out.push_str(&line[..end]);
            out.push('\n');
        }
        out
    }
    fn visit(file: &Path, base: &Path, depth: u32, seen: &mut BTreeSet<PathBuf>, out: &mut String) {
        if depth > 8 || !seen.insert(file.to_path_buf()) {
            return;
        }
        let Ok(bytes) = fs::read(file) else { return };
        let text = strip_comments(&String::from_utf8_lossy(&bytes));
        let re = Regex::new(r"\\(?:input|include|subfile)\s*\{([^}]+)\}").expect("regex");
        let mut last = 0;
        for c in re.captures_iter(&text) {
            let m = c.get(0).expect("match");
            out.push_str(&text[last..m.end()]);
            last = m.end();
            let name = c[1].trim();
            for cand in [base.join(name), base.join(format!("{name}.tex"))] {
                if cand.is_file() {
                    visit(&cand, base, depth + 1, seen, out);
                    break;
                }
            }
        }
        out.push_str(&text[last..]);
    }
    let base = main.parent().unwrap_or(Path::new("."));
    let mut out = String::new();
    visit(main, base, 0, &mut BTreeSet::new(), &mut out);
    out
}

/// The citation keys of a document in order of first appearance, the
/// arguments of its first `\bibliographystyle` and `\bibliography`.
pub fn scan_document(text: &str) -> (Vec<String>, Option<String>, Option<Vec<String>>) {
    let cite =
        Regex::new(r"\\(?:[a-zA-Z]*cite[a-zA-Z]*|nocite)\*?\s*(?:\[[^\]]*\]\s*){0,2}\{([^}]*)\}")
            .expect("regex");
    let mut keys = Vec::new();
    let mut seen = BTreeSet::new();
    for c in cite.captures_iter(text) {
        if c[0].starts_with("\\bibcite") {
            continue;
        }
        for k in c[1].split(',') {
            let k = k.trim();
            if !k.is_empty() && !k.contains(['\\', '#', ' ']) && seen.insert(k.to_owned()) {
                keys.push(k.to_owned());
            }
        }
    }
    let first_arg = |cmd: &str| {
        Regex::new(&format!(r"\\{cmd}\s*\{{([^}}]*)\}}"))
            .expect("regex")
            .captures(text)
            .map(|c| c[1].trim().to_owned())
    };
    let style = first_arg("bibliographystyle");
    let bibs = first_arg("bibliography").map(|b| {
        b.split(',')
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty())
            .collect()
    });
    (keys, style, bibs)
}

fn bibtex_corpus(kpse: &Kpse) -> Result<Vec<Def>> {
    let entries = corpus::manifest_entries()?;
    let mut defs = Vec::new();
    for e in entries {
        let Some(dir) = corpus::entry_dir(&e) else {
            continue;
        };
        let main = dir.join(&e.main);
        let text = document_text(&main);
        if text.contains("\\addbibresource") {
            continue;
        }
        let (keys, Some(style), Some(bibs)) = scan_document(&text) else {
            continue;
        };
        let base = main.parent().unwrap_or(&dir).to_path_buf();
        let mut files = Vec::new();
        let mut ok = true;
        for b in &bibs {
            match resolve(&base, b, "bib", kpse) {
                Some((f, p)) => files.push((f, Input::File(p))),
                None => ok = false,
            }
        }
        match resolve(&base, &style, "bst", kpse) {
            Some((f, p)) => files.push((f, Input::File(p))),
            None => ok = false,
        }
        if !ok {
            continue;
        }
        let mut variants = vec![("all", vec!["*".to_owned()])];
        if !keys.is_empty() && !keys.iter().any(|k| k == "*") {
            variants.insert(0, ("cited", keys.clone()));
        }
        for (variant, cites) in variants {
            let job = "paper".to_owned();
            let mut f = files.clone();
            f.insert(
                0,
                (
                    format!("{job}.aux"),
                    Input::Text(aux_text(&style, &cites, &bibs)),
                ),
            );
            defs.push(Def {
                id: format!("bibtex-corpus/{}/{variant}", e.name),
                tool: Tool::Bibtex,
                job,
                args: Vec::new(),
                files: f,
                latex: false,
                provenance: format!("corpus entry {} ({})", e.name, e.source),
            });
        }
    }
    Ok(defs)
}

/// The `% biber-options:` line of a `.tex` file.
fn biber_options(text: &str) -> Vec<String> {
    text.lines()
        .find_map(|l| l.strip_prefix("% biber-options:"))
        .map(|o| o.split_whitespace().map(str::to_owned).collect())
        .unwrap_or_default()
}

fn biber_unit() -> Result<Vec<Def>> {
    let dir = data_dir().join("biber");
    let bibs: Vec<(String, Input)> = sorted_files(&dir.join("bib"))
        .into_iter()
        .map(|p| {
            let name = p
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("")
                .to_owned();
            (name, Input::File(p))
        })
        .collect();
    let mut defs = Vec::new();
    for tex in sorted_files(&dir.join("tex")) {
        let Some(job) = tex
            .file_name()
            .and_then(|n| n.to_str())
            .and_then(|n| n.strip_suffix(".tex"))
        else {
            continue;
        };
        let text = fs::read_to_string(&tex).map_err(|e| format!("{}: {e}", tex.display()))?;
        let mut files = vec![(format!("{job}.tex"), Input::File(tex.clone()))];
        files.extend(bibs.iter().cloned());
        defs.push(Def {
            id: format!("biber-unit/{job}"),
            tool: Tool::Biber,
            job: job.to_owned(),
            args: biber_options(&text),
            files,
            latex: true,
            provenance: "biber/ (retex test data, CC0)".into(),
        });
    }
    Ok(defs)
}

fn biber_examples(kpse: &Kpse) -> Result<Vec<Def>> {
    let Some(dist) = kpse.var("TEXMFDIST") else {
        return Ok(Vec::new());
    };
    let dir = Path::new(&dist).join("doc/latex/biblatex/examples");
    let all = sorted_files(&dir);
    // The examples' copy of biblatex-examples.bib is left out: biber
    // finds the installed one, as in a document.
    let support: Vec<(String, Input)> = all
        .iter()
        .filter_map(|p| {
            let name = p.file_name()?.to_str()?;
            if name.starts_with("biblatex-examples") || name.ends_with(".pdf") {
                return None;
            }
            if name.ends_with(".tex") || name.ends_with(".tex.gz") {
                return None;
            }
            Some(match name.strip_suffix(".gz") {
                Some(n) => (n.to_owned(), Input::Gz(p.clone())),
                None => (name.to_owned(), Input::File(p.clone())),
            })
        })
        .collect();
    let mut defs = Vec::new();
    for p in &all {
        let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
        let (job, input) = if let Some(j) = name.strip_suffix(".tex.gz") {
            (j, Input::Gz(p.clone()))
        } else if let Some(j) = name.strip_suffix(".tex") {
            (j, Input::File(p.clone()))
        } else {
            continue;
        };
        let mut files = vec![(format!("{job}.tex"), input)];
        files.extend(support.iter().cloned());
        defs.push(Def {
            id: format!("biber-examples/{job}"),
            tool: Tool::Biber,
            job: job.to_owned(),
            args: Vec::new(),
            files,
            latex: true,
            provenance: format!("{} (biblatex, LPPL)", p.display()),
        });
    }
    Ok(defs)
}

/// Citation keys of biblatex-examples.bib that exercise cross-references,
/// sets and related entries, for sweeps that do not cite everything.
const SWEEP_CITES: &str = "westfahl:space,herrmann,stdmodel,knuth:ct,matuz:doody,kullback,\
moore,vangennep,cicero,aristotle:poetics,companion,sigfridsson,knuth:ct:a,knuth:ct:b,\
glashow,weinberg,salam,kant:kpv,kant:ku,worman,nussbaum,doody,bertram,aksin";

/// The option sweep: (name, biblatex options, citations).
pub fn sweep_variants() -> Vec<(String, String, String)> {
    let mut v: Vec<(String, String, String)> = Vec::new();
    let all = "*".to_owned();
    let mut add = |name: String, opts: String, cites: &str| v.push((name, opts, cites.to_owned()));
    for style in [
        "numeric",
        "numeric-comp",
        "alphabetic",
        "authoryear",
        "authortitle",
        "verbose",
        "reading",
        "draft",
    ] {
        add(format!("style-{style}"), format!("style={style}"), &all);
    }
    for sorting in [
        "nty", "nyt", "nyvt", "anyt", "anyvt", "ynt", "ydnt", "none", "debug",
    ] {
        add(
            format!("sorting-{sorting}"),
            format!("style=authoryear,sorting={sorting}"),
            &all,
        );
    }
    for (name, opts) in [
        ("maxnames-1", "maxnames=1,minnames=1"),
        ("maxnames-2", "maxnames=2,minnames=2"),
        ("maxnames-99", "maxnames=99,minnames=99"),
        ("maxbibnames", "maxcitenames=1,maxbibnames=99"),
        ("giveninits", "giveninits=true"),
        ("useprefix", "useprefix=true"),
        ("labelalpha", "labelalpha=true,maxalphanames=2"),
        ("labelnumber", "labelnumber=true,defernumbers=true"),
        ("labeltitle", "labeltitle=true,labeltitleyear=true"),
        ("singletitle", "singletitle=true"),
        (
            "uniquetitle",
            "uniquetitle=true,uniquebaretitle=true,uniquework=true",
        ),
        ("uniqueprimaryauthor", "uniqueprimaryauthor=true"),
        ("mincrossrefs-1", "mincrossrefs=1,minxrefs=1"),
        ("mincrossrefs-5", "mincrossrefs=5"),
        ("sortcase", "sortcase=false,sortupper=false"),
        ("sortlocale-de", "sortlocale=de_DE"),
        ("sortlocale-sv", "sortlocale=sv_SE"),
        (
            "dateuncertain",
            "dateuncertain=true,datecirca=true,dateera=christian",
        ),
        ("noroman", "noroman=true"),
        ("nohashothers", "nohashothers=true,nosortothers=true"),
    ] {
        add(name.to_owned(), format!("style=authoryear,{opts}"), &all);
        if name.starts_with("mincrossrefs") || name.starts_with("maxnames") {
            add(
                format!("{name}-cited"),
                format!("style=authoryear,{opts}"),
                SWEEP_CITES,
            );
        }
    }
    for (name, opts) in [
        ("alpha-max1", "maxalphanames=1,minalphanames=1"),
        ("alpha-max4", "maxalphanames=4,minalphanames=2"),
        ("alpha-cited", "maxalphanames=3"),
    ] {
        let cites = if name == "alpha-cited" {
            SWEEP_CITES
        } else {
            &all
        };
        add(name.to_owned(), format!("style=alphabetic,{opts}"), cites);
    }
    for un in [
        "false", "init", "full", "allinit", "allfull", "mininit", "minfull",
    ] {
        for ul in ["false", "true", "minyear"] {
            add(
                format!("unique-{un}-{ul}"),
                format!("style=authoryear,maxcitenames=2,uniquename={un},uniquelist={ul}"),
                &all,
            );
        }
    }
    v
}

fn biber_sweep() -> Vec<Def> {
    sweep_variants()
        .into_iter()
        .map(|(name, opts, cites)| {
            let tex = format!(
                "\\documentclass{{article}}\n\\usepackage[{opts}]{{biblatex}}\n\
                 \\addbibresource{{biblatex-examples.bib}}\n\\begin{{document}}\n\
                 \\nocite{{{cites}}}\n\\printbibliography\n\\end{{document}}\n"
            );
            Def {
                id: format!("biber-sweep/{name}"),
                tool: Tool::Biber,
                job: "sweep".into(),
                args: Vec::new(),
                files: vec![("sweep.tex".into(), Input::Text(tex.into_bytes()))],
                latex: true,
                provenance: format!("generated: biblatex options {opts}"),
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn specs() {
        let s = parse_specs("# c\nx plain a,b k1,* -min-crossrefs=1\n\ny alpha c *\n").unwrap();
        assert_eq!(s.len(), 2);
        assert_eq!(s[0].bibs, vec!["a", "b"]);
        assert_eq!(s[0].cites, vec!["k1", "*"]);
        assert_eq!(s[0].options, vec!["-min-crossrefs=1"]);
        assert!(parse_specs("x plain a").is_err());
    }

    #[test]
    fn committed_specs_parse() {
        let text = fs::read_to_string(data_dir().join("bibtex/cases.txt")).unwrap();
        let specs = parse_specs(&text).unwrap();
        let mut names = BTreeSet::new();
        for s in &specs {
            assert!(names.insert(&s.name), "duplicate case {}", s.name);
        }
    }

    #[test]
    fn document_scan() {
        let (keys, style, bibs) = scan_document(
            "\\cite{a,b} \\citep[p.~3]{c} \\citet*{a} \\nocite{d}\n\
             \\bibliographystyle{plainnat}\\bibliography{refs, more}",
        );
        assert_eq!(keys, vec!["a", "b", "c", "d"]);
        assert_eq!(style.as_deref(), Some("plainnat"));
        assert_eq!(bibs, Some(vec!["refs".to_owned(), "more".to_owned()]));
    }

    #[test]
    fn aux_refs() {
        let (s, d, i) = aux_references("\\bibstyle{plain}\\bibdata{a,b}\\@input{x.aux}");
        assert_eq!(
            (s, d, i),
            (
                vec!["plain".into()],
                vec!["a".into(), "b".into()],
                vec!["x.aux".into()]
            )
        );
    }
}
