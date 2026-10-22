//! Running BibTeX or biber from the pass driver.
//!
//! After a pass:
//!
//! * if biblatex wrote a control file (`<job>.bcf`), biber is run when the
//!   control file or a `.bib` file it names changed;
//! * otherwise, if the job's `.aux` file names a bibliography database
//!   (`\bibdata`), BibTeX is run when its inputs changed: the `\citation`,
//!   `\bibdata` and `\bibstyle` lines of the `.aux` files (following
//!   `\@input`), and the `.bib` and `.bst` files they name.
//!
//! A hash of the inputs is kept next to the `.bbl` file (`<job>.retex-bib`),
//! so unchanged documents do not rerun either tool. A `.bbl` file is never
//! remade while a database it needs is missing (a shipped bibliography).

use std::path::{Path, PathBuf};
use std::process::Command;

use retex_kpath::{FileFormat, Kpathsea};

/// What BibTeX reads, from the `.aux` files.
#[derive(Debug, Default, PartialEq, Eq)]
struct AuxBib {
    /// The relevant lines, in order.
    lines: Vec<String>,
    /// Database names from `\bibdata`.
    databases: Vec<String>,
    /// Style name from `\bibstyle`.
    style: Option<String>,
}

/// Collects the BibTeX lines of `aux` and of the `.aux` files it inputs.
/// Each file is read once: an `.aux` file that inputs itself (several
/// times) made the reading exponential.
fn read_aux(aux: &Path, out: &mut AuxBib, seen: &mut Vec<PathBuf>) {
    if seen.iter().any(|p| p == aux) || seen.len() >= 64 {
        return;
    }
    seen.push(aux.to_path_buf());
    let Ok(text) = std::fs::read(aux) else {
        return;
    };
    let text = String::from_utf8_lossy(&text);
    for line in text.lines() {
        let arg = |prefix: &str| {
            line.strip_prefix(prefix)
                .and_then(|r| r.strip_prefix('{'))
                .and_then(|r| r.rfind('}').map(|i| r[..i].to_owned()))
        };
        if let Some(a) = arg("\\citation") {
            out.lines.push(format!("citation:{a}"));
        } else if let Some(a) = arg("\\bibdata") {
            out.lines.push(format!("bibdata:{a}"));
            out.databases.extend(
                a.split(',')
                    .map(|s| s.trim().to_owned())
                    .filter(|s| !s.is_empty()),
            );
        } else if let Some(a) = arg("\\bibstyle") {
            out.lines.push(format!("bibstyle:{a}"));
            out.style = Some(a.trim().to_owned());
        } else if let Some(a) = arg("\\@input") {
            let p = aux.parent().unwrap_or(Path::new(".")).join(a);
            read_aux(&p, out, seen);
        }
    }
}

/// FNV-1a over a sequence of byte strings.
fn hash(parts: &[&[u8]]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for p in parts {
        for &b in p.iter().chain(b"\0") {
            h ^= u64::from(b);
            h = h.wrapping_mul(0x0100_0000_01b3);
        }
    }
    h
}

/// The outcome of [`update`].
pub enum Outcome {
    /// The document has no bibliography, or it is up to date.
    Unchanged,
    /// BibTeX ran and wrote a new `.bbl` file at this path.
    Ran(PathBuf),
    /// BibTeX ran and failed; its output is included.
    Failed(String),
}

/// Runs biber or BibTeX for job `job` in `dir` if their inputs changed.
pub fn update(dir: &Path, job: &str, kpse: &mut Kpathsea) -> Outcome {
    let bcf = dir.join(format!("{job}.bcf"));
    match std::fs::read(&bcf) {
        Ok(control) => update_biber(dir, job, &control, kpse),
        Err(_) => update_bibtex(dir, job, kpse),
    }
}

/// The `.bib` files named by the data sources of a biber control file.
fn bcf_datasources(control: &[u8]) -> Vec<String> {
    let text = String::from_utf8_lossy(control);
    let mut out = Vec::new();
    let mut rest = &text[..];
    while let Some(i) = rest.find("<bcf:datasource") {
        rest = &rest[i..];
        let Some(close) = rest.find('>') else { break };
        let attrs = &rest[..close];
        let body = &rest[close + 1..];
        let Some(end) = body.find("</bcf:datasource>") else {
            break;
        };
        if attrs.contains("type=\"file\"") {
            out.push(body[..end].trim().to_owned());
        }
        rest = &body[end..];
    }
    out
}

/// Runs biber if the control file or its data sources changed.
fn update_biber(dir: &Path, job: &str, control: &[u8], kpse: &mut Kpathsea) -> Outcome {
    let mut contents: Vec<Vec<u8>> = vec![b"biber".to_vec(), control.to_vec()];
    let mut missing = false;
    for name in bcf_datasources(control) {
        match read_input(dir, &name, FileFormat::Bib, kpse) {
            Some(data) => contents.push(data),
            None => missing = true,
        }
    }
    if missing && keep_bbl(dir, job) {
        return Outcome::Unchanged;
    }
    run_if_changed(dir, job, &contents, "biber")
}

/// Runs `tool` on `job` unless the hash of `contents` matches the one
/// recorded when the `.bbl` file was made.
fn run_if_changed(dir: &Path, job: &str, contents: &[Vec<u8>], tool: &str) -> Outcome {
    let parts: Vec<&[u8]> = contents.iter().map(Vec::as_slice).collect();
    let key = format!("{:016x}", hash(&parts));
    let bbl = dir.join(format!("{job}.bbl"));
    let state = dir.join(format!("{job}.retex-bib"));
    if bbl.is_file() && std::fs::read_to_string(&state).is_ok_and(|s| s.trim() == key) {
        return Outcome::Unchanged;
    }
    if crate::progress::enabled() {
        crate::progress::note(&format!("running {tool}"));
    } else {
        eprintln!("retex: running {tool} {job}");
    }
    let mut cmd = Command::new(tool);
    cmd.arg(job).current_dir(dir);
    if dir != Path::new(".") {
        // The tool runs in the output directory; the document's own
        // databases and styles are in the current one.
        if let Ok(cwd) = std::env::current_dir() {
            for var in ["BIBINPUTS", "BSTINPUTS"] {
                let old = std::env::var(var).unwrap_or_default();
                cmd.env(var, format!("{}:{old}", cwd.display()));
            }
        }
    }
    let out = cmd.output();
    match out {
        // BibTeX exits with 1 for warnings; biber with 0.
        Ok(o) if o.status.code().is_some_and(|c| c <= 1) => {
            let _ = std::fs::write(&state, format!("{key}\n"));
            Outcome::Ran(bbl)
        }
        Ok(o) => {
            let _ = std::fs::remove_file(&state);
            Outcome::Failed(String::from_utf8_lossy(&o.stdout).into_owned())
        }
        Err(e) => Outcome::Failed(format!("cannot run {tool}: {e}")),
    }
}

/// Runs BibTeX if its inputs changed.
fn update_bibtex(dir: &Path, job: &str, kpse: &mut Kpathsea) -> Outcome {
    let aux = dir.join(format!("{job}.aux"));
    let mut bib = AuxBib::default();
    read_aux(&aux, &mut bib, &mut Vec::new());
    if bib.databases.is_empty() {
        return Outcome::Unchanged;
    }
    // Hash the aux lines and the content of every database and the style.
    let mut contents: Vec<Vec<u8>> = vec![bib.lines.join("\n").into_bytes()];
    let mut missing = false;
    for name in &bib.databases {
        // BibTeX opens `<name>.bib` (`refs.bbl` is `refs.bbl.bib`).
        let file = match name.strip_suffix(".bib") {
            Some(_) => name.clone(),
            None => format!("{name}.bib"),
        };
        match read_input(dir, &file, FileFormat::Bib, kpse) {
            Some(data) => contents.push(data),
            None => missing = true,
        }
    }
    if let Some(style) = &bib.style {
        contents.push(read_input(dir, style, FileFormat::Bst, kpse).unwrap_or_default());
    }
    if missing && keep_bbl(dir, job) {
        return Outcome::Unchanged;
    }
    run_if_changed(dir, job, &contents, "bibtex")
}

/// The contents of the database or style `name`, looked up in `dir` and
/// then along the search path.
fn read_input(dir: &Path, name: &str, fmt: FileFormat, kpse: &mut Kpathsea) -> Option<Vec<u8>> {
    let local = dir.join(name);
    kpse.find_file(&local.to_string_lossy(), fmt)
        .or_else(|| kpse.find_file(name, fmt))
        .and_then(|p| std::fs::read(p).ok())
}

/// Whether to keep the `.bbl` file of a bibliography whose database is
/// missing: when there is one. arXiv papers ship the `.bbl` file without the databases it was
/// made from, and running the tool would replace the bibliography by an
/// empty one.
fn keep_bbl(dir: &Path, job: &str) -> bool {
    dir.join(format!("{job}.bbl")).is_file()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bcf_file_datasources() {
        let bcf = br#"<bcf:bibdata section="0">
    <bcf:datasource type="file" datatype="bibtex" glob="false">refs.bib</bcf:datasource>
    <bcf:datasource type="file" datatype="bibtex" glob="false">more.bib</bcf:datasource>
    <bcf:datasource type="url">http://x/y.bib</bcf:datasource>
  </bcf:bibdata>"#;
        assert_eq!(bcf_datasources(bcf), ["refs.bib", "more.bib"]);
    }

    #[test]
    fn aux_lines_follow_input() {
        let dir = std::env::temp_dir().join(format!("retex-bibaux-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("a.aux"),
            "\\relax\n\\citation{x,y}\n\\@input{b.aux}\n\\bibstyle{plain}\n\\bibdata{refs, more}\n",
        )
        .unwrap();
        std::fs::write(dir.join("b.aux"), "\\citation{z}\n\\bibcite{x}{1}\n").unwrap();
        let mut bib = AuxBib::default();
        read_aux(&dir.join("a.aux"), &mut bib, &mut Vec::new());
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(
            bib.lines,
            [
                "citation:x,y",
                "citation:z",
                "bibstyle:plain",
                "bibdata:refs, more"
            ]
        );
        assert_eq!(bib.databases, ["refs", "more"]);
        assert_eq!(bib.style.as_deref(), Some("plain"));
    }

    /// Found by fuzzing: an `.aux` file inputting itself many times.
    #[test]
    fn aux_inputting_itself() {
        let dir = std::env::temp_dir().join(format!("retex-bibaux2-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("a.aux"),
            format!("\\citation{{x}}\n{}", "\\@input{a.aux}\n".repeat(15)),
        )
        .unwrap();
        let mut bib = AuxBib::default();
        read_aux(&dir.join("a.aux"), &mut bib, &mut Vec::new());
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(bib.lines, ["citation:x"]);
    }
}
