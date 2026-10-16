//! Running BibTeX from the pass driver.
//!
//! After a pass, if the job's `.aux` file names a bibliography database
//! (`\bibdata`), BibTeX is run when its inputs changed since the `.bbl`
//! file was made: the `\citation`, `\bibdata` and `\bibstyle` lines of the
//! `.aux` files (following `\@input`), and the `.bib` and `.bst` files they
//! name. A hash of these inputs is kept next to the `.bbl` file
//! (`<job>.retex-bib`), so unchanged documents do not rerun BibTeX.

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
fn read_aux(aux: &Path, out: &mut AuxBib, depth: usize) {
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
        } else if let Some(a) = arg("\\@input")
            && depth < 16
        {
            let p = aux.parent().unwrap_or(Path::new(".")).join(a);
            read_aux(&p, out, depth + 1);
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

/// Runs BibTeX for job `job` in `dir` if its inputs changed.
pub fn update(dir: &Path, job: &str, kpse: &mut Kpathsea) -> Outcome {
    let aux = dir.join(format!("{job}.aux"));
    let mut bib = AuxBib::default();
    read_aux(&aux, &mut bib, 0);
    if bib.databases.is_empty() {
        return Outcome::Unchanged;
    }
    // Hash the aux lines and the content of every database and the style.
    let mut contents: Vec<Vec<u8>> = vec![bib.lines.join("\n").into_bytes()];
    for name in bib.databases.iter().chain(bib.style.iter()) {
        let fmt = if Some(name) == bib.style.as_ref() {
            FileFormat::Bst
        } else {
            FileFormat::Bib
        };
        let local = dir.join(name);
        let found = kpse
            .find_file(&local.to_string_lossy(), fmt)
            .or_else(|| kpse.find_file(name, fmt));
        contents.push(
            found
                .and_then(|p| std::fs::read(p).ok())
                .unwrap_or_default(),
        );
    }
    let parts: Vec<&[u8]> = contents.iter().map(Vec::as_slice).collect();
    let key = format!("{:016x}", hash(&parts));
    let bbl = dir.join(format!("{job}.bbl"));
    let state = dir.join(format!("{job}.retex-bib"));
    if bbl.is_file() && std::fs::read_to_string(&state).is_ok_and(|s| s.trim() == key) {
        return Outcome::Unchanged;
    }
    eprintln!("retex: running bibtex {job}");
    let out = Command::new("bibtex").arg(job).current_dir(dir).output();
    match out {
        // Exit status 1 means warnings only.
        Ok(o) if o.status.code().is_some_and(|c| c <= 1) => {
            let _ = std::fs::write(&state, format!("{key}\n"));
            Outcome::Ran(bbl)
        }
        Ok(o) => {
            let _ = std::fs::remove_file(&state);
            Outcome::Failed(String::from_utf8_lossy(&o.stdout).into_owned())
        }
        Err(e) => Outcome::Failed(format!("cannot run bibtex: {e}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
        read_aux(&dir.join("a.aux"), &mut bib, 0);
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
}
