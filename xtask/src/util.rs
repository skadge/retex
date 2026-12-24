//! Shared helpers: argument parsing, engine commands, temporary directories,
//! file copying, input expansion and process execution with timeouts.

use std::collections::{BTreeMap, HashSet};
use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

/// The `SOURCE_DATE_EPOCH` used for every engine run (2023-11-14 22:13:20 UTC).
pub const SOURCE_DATE_EPOCH: &str = "1700000000";

/// Error type of the xtask commands: a message for the user.
pub type Result<T> = std::result::Result<T, String>;

/// The workspace root (the parent of the `xtask` directory).
pub fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("xtask lives inside the workspace")
        .to_path_buf()
}

/// A minimal command-line parser: `--name value`, `--name=value`, `-j N`,
/// boolean flags and positional arguments.
pub struct Args {
    items: Vec<String>,
}

impl Args {
    /// Wraps the arguments following the subcommand name.
    pub fn new(items: Vec<String>) -> Self {
        Args { items }
    }

    /// Removes and returns the value of option `name` (and its aliases).
    pub fn value(&mut self, names: &[&str]) -> Result<Option<String>> {
        let mut i = 0;
        let mut found = None;
        while i < self.items.len() {
            let item = &self.items[i];
            if let Some(name) = names.iter().find(|n| item == *n) {
                if i + 1 >= self.items.len() {
                    return Err(format!("option {name} needs a value"));
                }
                found = Some(self.items.remove(i + 1));
                self.items.remove(i);
                continue;
            }
            if let Some(v) = names.iter().find_map(|n| {
                item.strip_prefix(n)
                    .and_then(|rest| rest.strip_prefix('='))
                    .map(str::to_string)
            }) {
                found = Some(v);
                self.items.remove(i);
                continue;
            }
            i += 1;
        }
        Ok(found)
    }

    /// Removes and returns a parsed option value.
    pub fn parsed<T: std::str::FromStr>(&mut self, names: &[&str]) -> Result<Option<T>> {
        match self.value(names)? {
            None => Ok(None),
            Some(v) => v
                .parse()
                .map(Some)
                .map_err(|_| format!("invalid value {v:?} for {}", names[0])),
        }
    }

    /// Removes a boolean flag, returning whether it was present.
    pub fn flag(&mut self, name: &str) -> bool {
        let before = self.items.len();
        self.items.retain(|a| a != name);
        before != self.items.len()
    }

    /// Returns the remaining (positional) arguments; fails on unknown options.
    pub fn positional(self) -> Result<Vec<String>> {
        if let Some(opt) = self
            .items
            .iter()
            .find(|a| a.starts_with('-') && a.len() > 1)
        {
            return Err(format!("unknown option {opt}"));
        }
        Ok(self.items)
    }
}

/// An engine command line: a program plus leading arguments, given by the
/// user as one string (`--engine "target/release/retex --passes=1"`).
#[derive(Clone, Debug)]
pub struct EngineCmd {
    /// The program, made absolute if it was given as a relative path.
    pub program: String,
    /// Arguments placed before the per-run arguments.
    pub args: Vec<String>,
}

impl EngineCmd {
    /// Parses a command string with simple shell-like quoting. Relative
    /// program paths (containing a `/`) are resolved against `base`.
    pub fn parse(spec: &str, base: &Path) -> Result<Self> {
        let words = split_words(spec)?;
        let mut it = words.into_iter();
        let mut program = it.next().ok_or("empty engine command")?;
        if program.contains('/') && !Path::new(&program).is_absolute() {
            program = base.join(&program).to_string_lossy().into_owned();
        }
        Ok(EngineCmd {
            program,
            args: it.collect(),
        })
    }

    /// A [`Command`] running the engine with its leading arguments.
    pub fn command(&self) -> Command {
        let mut c = Command::new(&self.program);
        c.args(&self.args);
        c
    }

    /// The command as one shell-quoted string.
    pub fn shell_string(&self) -> String {
        std::iter::once(&self.program)
            .chain(&self.args)
            .map(|w| shell_quote(w))
            .collect::<Vec<_>>()
            .join(" ")
    }

    /// The base name of the program (`lualatex`, `retex`, ...).
    pub fn program_name(&self) -> String {
        Path::new(&self.program)
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default()
    }

    /// Checks that the program exists (as a path or on `PATH`).
    pub fn check_exists(&self) -> Result<()> {
        if self.program.contains('/') {
            if Path::new(&self.program).is_file() {
                return Ok(());
            }
        } else if which(&self.program).is_some() {
            return Ok(());
        }
        Err(format!(
            "engine `{}` not found (build it with `cargo build --release` or pass --engine)",
            self.program
        ))
    }

    /// First line of `--version`, or a placeholder.
    pub fn version_line(&self) -> String {
        self.command()
            .arg("--version")
            .stdin(Stdio::null())
            .output()
            .ok()
            .and_then(|o| {
                String::from_utf8_lossy(&o.stdout)
                    .lines()
                    .next()
                    .map(str::to_string)
            })
            .unwrap_or_else(|| "(unknown)".into())
    }
}

/// Splits a command string into words, honouring single and double quotes
/// and backslash escapes.
pub fn split_words(s: &str) -> Result<Vec<String>> {
    let mut words = Vec::new();
    let mut cur = String::new();
    let mut in_word = false;
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        match c {
            '\'' => {
                in_word = true;
                loop {
                    match chars.next() {
                        Some('\'') => break,
                        Some(c) => cur.push(c),
                        None => return Err(format!("unterminated quote in {s:?}")),
                    }
                }
            }
            '"' => {
                in_word = true;
                loop {
                    match chars.next() {
                        Some('"') => break,
                        Some('\\') => cur.extend(chars.next()),
                        Some(c) => cur.push(c),
                        None => return Err(format!("unterminated quote in {s:?}")),
                    }
                }
            }
            '\\' => {
                in_word = true;
                cur.extend(chars.next());
            }
            c if c.is_whitespace() => {
                if in_word {
                    words.push(std::mem::take(&mut cur));
                    in_word = false;
                }
            }
            c => {
                in_word = true;
                cur.push(c);
            }
        }
    }
    if in_word {
        words.push(cur);
    }
    Ok(words)
}

/// Quotes a word for `/bin/sh` if needed.
pub fn shell_quote(w: &str) -> String {
    if !w.is_empty()
        && w.chars()
            .all(|c| c.is_ascii_alphanumeric() || "/._-+=:,@%".contains(c))
    {
        w.to_string()
    } else {
        format!("'{}'", w.replace('\'', r"'\''"))
    }
}

/// Finds a program on `PATH`.
pub fn which(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|d| d.join(name))
        .find(|p| p.is_file())
}

/// Requires that the external tools are installed.
pub fn require_tools(tools: &[&str]) -> Result<()> {
    let missing: Vec<_> = tools.iter().filter(|t| which(t).is_none()).collect();
    if missing.is_empty() {
        Ok(())
    } else {
        Err(format!("required tools not found on PATH: {missing:?}"))
    }
}

/// A temporary directory, removed on drop unless kept.
pub struct TempDir {
    path: PathBuf,
    keep: bool,
}

impl TempDir {
    /// Creates a fresh directory under the system temporary directory.
    pub fn new(label: &str, keep: bool) -> Result<Self> {
        static COUNTER: AtomicU32 = AtomicU32::new(0);
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("retex-xtask-{}-{n}-{label}", std::process::id()));
        if path.exists() {
            fs::remove_dir_all(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        }
        fs::create_dir_all(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        Ok(TempDir { path, keep })
    }

    /// The directory path.
    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        if !self.keep {
            let _ = fs::remove_dir_all(&self.path);
        }
    }
}

/// Extensions of files produced by TeX runs, not copied as support files.
const GENERATED_EXTS: &[&str] = &[
    "log",
    "aux",
    "toc",
    "lof",
    "lot",
    "out",
    "fls",
    "nav",
    "snm",
    "vrb",
    "bbl",
    "blg",
    "idx",
    "ind",
    "ilg",
    "fdb_latexmk",
    "synctex",
    "gz",
    "retex",
];

/// Copies the support files of a document directory (recursively), skipping
/// hidden entries and generated files.
pub fn copy_support_files(src: &Path, dst: &Path) -> Result<()> {
    let entries = fs::read_dir(src).map_err(|e| format!("{}: {e}", src.display()))?;
    for entry in entries {
        let entry = entry.map_err(|e| e.to_string())?;
        let name = entry.file_name();
        let name_s = name.to_string_lossy();
        if name_s.starts_with('.') {
            continue;
        }
        let path = entry.path();
        let ty = entry.file_type().map_err(|e| e.to_string())?;
        if ty.is_dir() {
            let sub = dst.join(&name);
            fs::create_dir_all(&sub).map_err(|e| e.to_string())?;
            copy_support_files(&path, &sub)?;
        } else if !path
            .extension()
            .and_then(OsStr::to_str)
            .is_some_and(|e| GENERATED_EXTS.contains(&e))
        {
            fs::copy(&path, dst.join(&name)).map_err(|e| format!("{}: {e}", path.display()))?;
        }
    }
    Ok(())
}

/// Copies the directory of the document `file` into `dst` (see
/// [`copy_support_files`]) and removes a stale PDF of the document itself, so
/// that an engine that writes no PDF cannot pass with a copied one.
pub fn copy_document_dir(file: &Path, dst: &Path) -> Result<()> {
    copy_support_files(file.parent().ok_or("input has no parent directory")?, dst)?;
    if let Some(stem) = file.file_stem() {
        let mut pdf = stem.to_os_string();
        pdf.push(".pdf");
        let _ = fs::remove_file(dst.join(pdf));
    }
    Ok(())
}

/// Copies a directory tree with every file in it, generated ones such as a
/// shipped `.bbl` included, skipping hidden entries and symbolic links (the
/// tree may come from an untrusted archive).
pub fn copy_tree(src: &Path, dst: &Path) -> Result<()> {
    fs::create_dir_all(dst).map_err(|e| format!("{}: {e}", dst.display()))?;
    for entry in fs::read_dir(src).map_err(|e| format!("{}: {e}", src.display()))? {
        let entry = entry.map_err(|e| e.to_string())?;
        let name = entry.file_name();
        if name.to_string_lossy().starts_with('.') {
            continue;
        }
        let (from, to) = (entry.path(), dst.join(&name));
        let ty = entry.file_type().map_err(|e| e.to_string())?;
        if ty.is_dir() {
            copy_tree(&from, &to)?;
        } else if ty.is_file() {
            fs::copy(&from, &to).map_err(|e| format!("{}: {e}", from.display()))?;
            // The archive's modification times: packages compare them
            // (epstopdf converts an EPS figure again when it is newer
            // than the converted PDF shipped with it, at the resolution of
            // a second, so copies made at the time of the run would decide
            // by chance).
            if let Ok(time) = entry.metadata().and_then(|m| m.modified()) {
                let _ = fs::File::options()
                    .write(true)
                    .open(&to)
                    .and_then(|f| f.set_modified(time));
            }
        }
    }
    Ok(())
}

/// Mirrors a directory tree with hard links (falling back to copies),
/// skipping the top-level entries named in `skip`.
pub fn link_tree(src: &Path, dst: &Path, skip: &[&str]) -> Result<()> {
    fs::create_dir_all(dst).map_err(|e| format!("{}: {e}", dst.display()))?;
    for entry in fs::read_dir(src).map_err(|e| format!("{}: {e}", src.display()))? {
        let entry = entry.map_err(|e| e.to_string())?;
        let name = entry.file_name();
        if skip.iter().any(|s| OsStr::new(s) == name) {
            continue;
        }
        let (from, to) = (entry.path(), dst.join(&name));
        if entry.file_type().map_err(|e| e.to_string())?.is_dir() {
            link_tree(&from, &to, &[])?;
        } else if fs::hard_link(&from, &to).is_err() {
            fs::copy(&from, &to).map_err(|e| format!("{}: {e}", from.display()))?;
        }
    }
    Ok(())
}

/// Expands command-line inputs: a `.tex` file, a directory (all documents
/// below it, i.e. `.tex` files containing `\documentclass`), or a glob
/// pattern (`*`, `?`, `**`).
pub fn expand_inputs(specs: &[String]) -> Result<Vec<PathBuf>> {
    let mut out = Vec::new();
    for spec in specs {
        let p = Path::new(spec);
        if spec.contains(['*', '?']) {
            let matches = glob(spec);
            if matches.is_empty() {
                return Err(format!("no files match {spec}"));
            }
            out.extend(matches.into_iter().filter(|p| p.is_file()));
        } else if p.is_dir() {
            let mut found = Vec::new();
            find_documents(p, &mut found);
            if found.is_empty() {
                return Err(format!("no LaTeX documents found in {spec}"));
            }
            out.extend(found);
        } else if p.is_file() {
            out.push(p.to_path_buf());
        } else {
            return Err(format!("{spec}: no such file or directory"));
        }
    }
    out.sort();
    out.dedup();
    Ok(out)
}

fn find_documents(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let p = entry.path();
        if entry.file_name().to_string_lossy().starts_with('.') {
            continue;
        }
        if p.is_dir() {
            find_documents(&p, out);
        } else if p.extension().is_some_and(|e| e == "tex")
            && fs::read_to_string(&p).is_ok_and(|s| s.contains("\\documentclass"))
        {
            out.push(p);
        }
    }
}

/// Matches a glob pattern against the file system.
pub fn glob(pattern: &str) -> Vec<PathBuf> {
    let (root, rest) = if let Some(r) = pattern.strip_prefix('/') {
        (PathBuf::from("/"), r)
    } else {
        (PathBuf::from("."), pattern)
    };
    let comps: Vec<&str> = rest.split('/').filter(|c| !c.is_empty()).collect();
    let mut out = Vec::new();
    glob_walk(&root, &comps, &mut out);
    out.into_iter()
        .map(|p| p.strip_prefix("./").map(Path::to_path_buf).unwrap_or(p))
        .collect()
}

fn glob_walk(dir: &Path, comps: &[&str], out: &mut Vec<PathBuf>) {
    let Some((first, rest)) = comps.split_first() else {
        out.push(dir.to_path_buf());
        return;
    };
    if *first == "**" {
        glob_walk(dir, rest, out);
        if let Ok(entries) = fs::read_dir(dir) {
            for e in entries.flatten() {
                if e.path().is_dir() && !e.file_name().to_string_lossy().starts_with('.') {
                    glob_walk(&e.path(), comps, out);
                }
            }
        }
    } else if !first.contains(['*', '?']) {
        let next = dir.join(first);
        if next.exists() {
            glob_walk(&next, rest, out);
        }
    } else if let Ok(entries) = fs::read_dir(dir) {
        let mut names: Vec<_> = entries
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|n| wildcard_match(first, n) && (first.starts_with('.') || !n.starts_with('.')))
            .collect();
        names.sort();
        for n in names {
            glob_walk(&dir.join(n), rest, out);
        }
    }
}

/// Matches `*` and `?` wildcards against a single path component.
pub fn wildcard_match(pat: &str, s: &str) -> bool {
    let (p, s): (Vec<char>, Vec<char>) = (pat.chars().collect(), s.chars().collect());
    let (mut pi, mut si) = (0, 0);
    let (mut star, mut mark) = (None, 0);
    while si < s.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == s[si]) {
            pi += 1;
            si += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star = Some(pi);
            mark = si;
            pi += 1;
        } else if let Some(st) = star {
            pi = st + 1;
            mark += 1;
            si = mark;
        } else {
            return false;
        }
    }
    p[pi..].iter().all(|&c| c == '*')
}

/// Outcome of a process run with a timeout.
pub struct RunOutcome {
    /// Exit status, or `None` if the process was killed after the timeout.
    pub status: Option<ExitStatus>,
    /// Wall-clock duration.
    pub elapsed: Duration,
}

/// Runs a command with stdin closed and stdout/stderr redirected to `output`,
/// killing it after `timeout`.
pub fn run_logged(cmd: &mut Command, output: &Path, timeout: Duration) -> Result<RunOutcome> {
    let out = fs::File::create(output).map_err(|e| format!("{}: {e}", output.display()))?;
    let err = out.try_clone().map_err(|e| e.to_string())?;
    cmd.stdin(Stdio::null()).stdout(out).stderr(err);
    let start = Instant::now();
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("cannot run {:?}: {e}", cmd.get_program()))?;
    loop {
        if let Some(status) = child.try_wait().map_err(|e| e.to_string())? {
            return Ok(RunOutcome {
                status: Some(status),
                elapsed: start.elapsed(),
            });
        }
        if start.elapsed() > timeout {
            let _ = child.kill();
            let _ = child.wait();
            return Ok(RunOutcome {
                status: None,
                elapsed: start.elapsed(),
            });
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Sets the environment that makes TeX runs deterministic and side-effect
/// free: a fixed `SOURCE_DATE_EPOCH`, `FORCE_SOURCE_DATE=1`, and
/// `MKTEXFMT=0` so that kpathsea never builds formats into the user's tree.
pub fn deterministic_env(cmd: &mut Command) -> &mut Command {
    cmd.env("SOURCE_DATE_EPOCH", SOURCE_DATE_EPOCH)
        .env("FORCE_SOURCE_DATE", "1")
        .env("MKTEXFMT", "0")
}

/// Content hashes (FNV-1a) of the files directly in `dir`, by name.
pub fn snapshot_dir(dir: &Path) -> BTreeMap<String, u64> {
    let mut map = BTreeMap::new();
    if let Ok(entries) = fs::read_dir(dir) {
        for e in entries.flatten() {
            if let Ok(bytes) = fs::read(e.path()) {
                let mut h: u64 = 0xcbf2_9ce4_8422_2325;
                for b in bytes {
                    h = (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3);
                }
                map.insert(e.file_name().to_string_lossy().into_owned(), h);
            }
        }
    }
    map
}

/// Median and minimum of a sample, in seconds.
pub fn median_min(samples: &[f64]) -> (f64, f64) {
    let mut v = samples.to_vec();
    v.sort_by(f64::total_cmp);
    let n = v.len();
    if n == 0 {
        return (f64::NAN, f64::NAN);
    }
    let median = if n % 2 == 1 {
        v[n / 2]
    } else {
        (v[n / 2 - 1] + v[n / 2]) / 2.0
    };
    (median, v[0])
}

/// Current Unix time in seconds.
pub fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Writes a JSON value, pretty-printed with a trailing newline.
pub fn write_json(path: &Path, value: &serde_json::Value) -> Result<()> {
    let mut s = serde_json::to_string_pretty(value).map_err(|e| e.to_string())?;
    s.push('\n');
    fs::write(path, s).map_err(|e| format!("{}: {e}", path.display()))
}

/// Reads a JSON file, returning `None` if it does not exist or is invalid.
pub fn read_json(path: &Path) -> Option<serde_json::Value> {
    serde_json::from_str(&fs::read_to_string(path).ok()?).ok()
}

/// Path relative to the workspace root when possible, for display.
pub fn display_path(p: &Path) -> String {
    let root = workspace_root();
    p.strip_prefix(&root)
        .unwrap_or(p)
        .to_string_lossy()
        .into_owned()
}

/// The files under `dir` (recursively) whose extension is `ext`, sorted.
pub fn files_with_extension(dir: &Path, ext: &str) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&d) else {
            continue;
        };
        for e in entries.flatten() {
            let p = e.path();
            if p.is_dir() {
                stack.push(p);
            } else if p.extension().is_some_and(|x| x == ext) {
                out.push(p);
            }
        }
    }
    out.sort();
    out
}

/// FNV-1a (64 bits) over length-prefixed items: cache keys, not security.
pub struct Hasher(u64);

impl Hasher {
    pub fn new() -> Self {
        Hasher(0xcbf2_9ce4_8422_2325)
    }

    fn raw(&mut self, b: &[u8]) {
        for &x in b {
            self.0 = (self.0 ^ u64::from(x)).wrapping_mul(0x100_0000_01b3);
        }
    }

    pub fn bytes(&mut self, b: &[u8]) {
        self.raw(&(b.len() as u64).to_le_bytes());
        self.raw(b);
    }

    pub fn str(&mut self, s: &str) {
        self.bytes(s.as_bytes());
    }

    pub fn hex(&self) -> String {
        format!("{:016x}", self.0)
    }
}

/// SHA-256 of a file, with `sha256sum`.
pub fn sha256(path: &Path) -> Result<String> {
    let out = Command::new("sha256sum")
        .arg(path)
        .output()
        .map_err(|e| format!("cannot run sha256sum: {e}"))?;
    let digest = String::from_utf8_lossy(&out.stdout)
        .split_whitespace()
        .next()
        .unwrap_or("")
        .to_string();
    if !out.status.success() || digest.len() != 64 {
        return Err(format!("sha256sum failed on {}", path.display()));
    }
    Ok(digest)
}

/// Builds the example `name` of `package` in release mode; returns its
/// path.
pub fn build_example(package: &str, name: &str) -> Result<String> {
    let status = Command::new(env!("CARGO"))
        .args(["build", "--release", "-p", package, "--example", name])
        .status()
        .map_err(|e| format!("cannot run cargo: {e}"))?;
    if !status.success() {
        return Err(format!("building {name} failed"));
    }
    let root = workspace_root();
    let target = std::env::var_os("CARGO_TARGET_DIR")
        .filter(|v| !v.is_empty())
        .map(|t| root.join(t))
        .unwrap_or_else(|| root.join("target"));
    Ok(target
        .join("release/examples")
        .join(format!("{name}{}", std::env::consts::EXE_SUFFIX))
        .to_string_lossy()
        .into_owned())
}

/// The gate: nothing that passed in the baseline fails now.
/// `records` are the id, the status and the note of each case.
pub fn gate<'a>(
    records: impl Iterator<Item = (&'a str, &'a str, &'a str)>,
    baseline: Option<&Path>,
) -> bool {
    let Some(path) = baseline else {
        println!("no baseline to compare with");
        return true;
    };
    let Some(doc) = read_json(path) else {
        println!("cannot read the baseline {}", path.display());
        return false;
    };
    let passed: HashSet<String> = doc
        .get("cases")
        .and_then(serde_json::Value::as_array)
        .into_iter()
        .flatten()
        .filter(|c| c.get("status").and_then(serde_json::Value::as_str) == Some("pass"))
        .filter_map(|c| {
            c.get("id")
                .and_then(serde_json::Value::as_str)
                .map(str::to_owned)
        })
        .collect();
    let (mut regressed, mut newly) = (0, 0);
    for (id, status, note) in records {
        match (status == "pass", passed.contains(id)) {
            (false, true) => {
                println!("regressed: {id} ({status}) {note}");
                regressed += 1;
            }
            (true, false) => newly += 1,
            _ => {}
        }
    }
    println!(
        "against {}: {regressed} regressed, {newly} newly passing",
        display_path(path)
    );
    regressed == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words() {
        assert_eq!(
            split_words(r#"a 'b c' "d\"e" f\ g"#).unwrap(),
            vec!["a", "b c", "d\"e", "f g"]
        );
    }

    #[test]
    fn wildcards() {
        assert!(wildcard_match("*.tex", "m0.tex"));
        assert!(wildcard_match("m?.t*", "m0.tex"));
        assert!(!wildcard_match("*.tex", "m0.pdf"));
        assert!(wildcard_match("*", ""));
    }

    #[test]
    fn args() {
        let mut a = Args::new(
            ["x.tex", "--engine", "lualatex", "--runs=3", "--keep"]
                .map(String::from)
                .to_vec(),
        );
        assert_eq!(a.value(&["--engine"]).unwrap().as_deref(), Some("lualatex"));
        assert_eq!(a.parsed::<u32>(&["--runs"]).unwrap(), Some(3));
        assert!(a.flag("--keep"));
        assert_eq!(a.positional().unwrap(), vec!["x.tex"]);
    }

    #[test]
    fn medians() {
        assert_eq!(median_min(&[3.0, 1.0, 2.0]), (2.0, 1.0));
        assert_eq!(median_min(&[4.0, 1.0, 2.0, 3.0]), (2.5, 1.0));
    }

    #[test]
    fn quoting() {
        assert_eq!(shell_quote("/usr/bin/x"), "/usr/bin/x");
        assert_eq!(shell_quote("a b"), "'a b'");
    }

    /// The keys of the caches on disk depend on it.
    #[test]
    fn hashes() {
        let mut h = Hasher::new();
        assert_eq!(h.hex(), "cbf29ce484222325");
        h.str("a");
        h.bytes(&[]);
        assert_eq!(h.hex(), "ffd80a178d19199f");
    }

    #[test]
    fn regressions() {
        let path = std::env::temp_dir().join(format!("xtask-gate-{}.json", std::process::id()));
        let cases = serde_json::json!({"cases": [
            {"id": "a", "status": "pass"}, {"id": "b", "status": "fail"}
        ]});
        write_json(&path, &cases).unwrap();
        let ok =
            |r: &[(&'static str, &'static str, &'static str)]| gate(r.iter().copied(), Some(&path));
        assert!(ok(&[
            ("a", "pass", ""),
            ("b", "error", ""),
            ("c", "fail", "")
        ]));
        assert!(!ok(&[("a", "fail", "why"), ("b", "pass", "")]));
        let _ = std::fs::remove_file(&path);
        assert!(gate(std::iter::empty(), None));
    }
}
