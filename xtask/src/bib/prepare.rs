//! Materializes cases: each in its own directory of the cache with every
//! input a run reads, so that the reference program and the candidate
//! read the same files whatever is installed.
//!
//! A biber case is first compiled with lualatex (`-draftmode`) for its
//! `.bcf` file; the case keeps the `.bcf` file and the data sources it
//! names (found beside the document, else with kpsewhich). A case is
//! prepared again when its inputs (or lualatex's version) change: the
//! key is a hash of them, written to `case.json`.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use regex::Regex;
use serde_json::{Value, json};

use super::cases::{Def, Kpse};
use super::{Hasher, Layout};
use crate::util::{self, Result};

/// A prepared case.
#[derive(Clone, Debug)]
pub struct Case {
    pub def: Def,
    /// Its directory (the inputs, and `case.json`).
    pub dir: PathBuf,
    /// The hash of its inputs.
    pub key: String,
}

/// Prepares one case (or finds it prepared); `Err` if its inputs cannot
/// be produced (the LaTeX run wrote no `.bcf` file).
pub fn prepare(def: &Def, layout: &Layout, latex_version: &str, kpse: &Kpse) -> Result<Case> {
    let mut h = Hasher::new();
    h.str(&def.id);
    h.str(def.tool.name());
    h.str(&def.job);
    for a in &def.args {
        h.str(a);
    }
    let mut contents = Vec::new();
    for (name, input) in &def.files {
        let bytes = input.read()?;
        h.str(name);
        h.bytes(&bytes);
        contents.push((name.clone(), bytes));
    }
    if def.latex {
        h.str(latex_version);
    }
    let key = h.hex();
    let dir = layout.case_dir(&def.id);
    let meta = dir.join("case.json");
    if let Some(v) = util::read_json(&meta)
        && v.get("key").and_then(Value::as_str) == Some(key.as_str())
    {
        if let Some(e) = v.get("error").and_then(Value::as_str) {
            return Err(e.to_owned());
        }
        return Ok(Case {
            def: def.clone(),
            dir,
            key,
        });
    }
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let result = if def.latex {
        compile(def, &contents, &dir, layout, kpse)
    } else {
        contents
            .iter()
            .try_for_each(|(name, bytes)| write_file(&dir.join(name), bytes))
    };
    let files: Vec<String> = list_files(&dir);
    let mut doc = json!({
        "id": def.id,
        "tool": def.tool.name(),
        "job": def.job,
        "args": def.args,
        "provenance": def.provenance,
        "key": key,
        "files": files,
    });
    if let Err(e) = &result {
        doc["error"] = json!(e);
    }
    util::write_json(&meta, &doc)?;
    result.map(|()| Case {
        def: def.clone(),
        dir,
        key,
    })
}

fn write_file(path: &Path, bytes: &[u8]) -> Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    }
    fs::write(path, bytes).map_err(|e| format!("{}: {e}", path.display()))
}

/// The files below `dir`, relative to it, sorted (`case.json` left out).
pub fn list_files(dir: &Path) -> Vec<String> {
    fn walk(base: &Path, dir: &Path, out: &mut Vec<String>) {
        for e in fs::read_dir(dir).into_iter().flatten().flatten() {
            let p = e.path();
            if p.is_dir() {
                walk(base, &p, out);
            } else if let Ok(rel) = p.strip_prefix(base) {
                let rel = rel.to_string_lossy().replace('\\', "/");
                if rel != "case.json" {
                    out.push(rel);
                }
            }
        }
    }
    let mut out = Vec::new();
    walk(dir, dir, &mut out);
    out.sort();
    out
}

/// Runs lualatex on the document for its `.bcf` file, and copies that
/// file and the data sources it names into `dir`.
fn compile(
    def: &Def,
    contents: &[(String, Vec<u8>)],
    dir: &Path,
    layout: &Layout,
    kpse: &Kpse,
) -> Result<()> {
    let build = layout.build_dir(&def.id);
    let _ = fs::remove_dir_all(&build);
    for (name, bytes) in contents {
        write_file(&build.join(name), bytes)?;
    }
    let mut cmd = Command::new("lualatex");
    cmd.current_dir(&build)
        .args(["-interaction=nonstopmode", "-draftmode"])
        .arg(format!("{}.tex", def.job));
    util::deterministic_env(&mut cmd);
    let out = util::run_logged(
        &mut cmd,
        &build.join("lualatex.out"),
        Duration::from_secs(300),
    )?;
    let bcf = build.join(format!("{}.bcf", def.job));
    if out.status.is_none() {
        return Err("lualatex timed out".into());
    }
    if !bcf.is_file() {
        let log = fs::read_to_string(build.join(format!("{}.log", def.job))).unwrap_or_default();
        let first_error = log
            .lines()
            .find(|l| l.starts_with('!'))
            .unwrap_or("no .bcf file written");
        return Err(format!("lualatex: {first_error}"));
    }
    let text = fs::read_to_string(&bcf).map_err(|e| format!("{}: {e}", bcf.display()))?;
    write_file(&dir.join(format!("{}.bcf", def.job)), text.as_bytes())?;
    for name in datasources(&text) {
        if Path::new(&name).is_absolute() || name.contains("..") {
            return Err(format!("data source {name} is not a relative path"));
        }
        let local = build.join(&name);
        let src = if local.is_file() {
            Some(local)
        } else {
            kpse.find(&name)
        };
        match src {
            Some(p) => {
                let bytes = fs::read(&p).map_err(|e| format!("{}: {e}", p.display()))?;
                write_file(&dir.join(&name), &bytes)?;
            }
            // A missing data source is a case of its own.
            None => continue,
        }
    }
    let _ = fs::remove_dir_all(&build);
    Ok(())
}

/// The file data sources of a `.bcf` file.
pub fn datasources(bcf: &str) -> Vec<String> {
    let re = Regex::new(r#"<bcf:datasource([^>]*)>([^<]+)</bcf:datasource>"#).expect("regex");
    let mut out: Vec<String> = re
        .captures_iter(bcf)
        .filter(|c| !c[1].contains("type=\"") || c[1].contains("type=\"file\""))
        .map(|c| c[2].trim().to_owned())
        .collect();
    out.sort();
    out.dedup();
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bcf_datasources() {
        let bcf = r#"<bcf:datasource type="file" datatype="bibtex" glob="false">b.bib</bcf:datasource>
  <bcf:datasource type="file" datatype="bibtex">a.bib</bcf:datasource>
  <bcf:datasource type="file" datatype="bibtex">a.bib</bcf:datasource>"#;
        assert_eq!(datasources(bcf), vec!["a.bib", "b.bib"]);
    }
}
