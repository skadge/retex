//! `cargo xtask corpus add`: new manifest entries.
//!
//! Each source is downloaded into the cache and hashed; the main file and
//! the tags are detected (see [`super::detect`]); then lualatex compiles it
//! (the reference run of `corpus run`, which is cached). An entry that
//! lualatex compiles cleanly (exit 0 and a PDF) is appended as is; one that
//! fails is appended with `exclude` giving the reason, and its unpacked
//! tree is deleted.

use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use super::detect;
use super::fetch::{self, ArxivPaper};
use super::manifest::{self, Entry, Source};
use super::run;
use crate::util::Result;

/// Options of `corpus add`.
pub struct AddOptions {
    /// Main file (one source only).
    pub main: Option<String>,
    /// Entry name (one source only).
    pub name: Option<String>,
    /// Title (one source only).
    pub title: Option<String>,
    /// Extra tags.
    pub tags: Vec<String>,
    /// Compile with lualatex before adding.
    pub check: bool,
    /// Parallel lualatex checks.
    pub jobs: usize,
    /// Download size limit.
    pub max_size: u64,
    /// Limit of each lualatex run.
    pub timeout: Duration,
}

/// The arXiv archive (`math`, `cs`, `physics`, ...) of a primary category,
/// used as a tag.
fn arxiv_field(category: &str) -> String {
    let archive = category.split('.').next().unwrap_or(category);
    match archive {
        "hep-th" | "hep-ph" | "hep-ex" | "hep-lat" | "gr-qc" | "quant-ph" | "nucl-th"
        | "nucl-ex" | "astro-ph" | "cond-mat" | "math-ph" | "nlin" | "physics" => "physics".into(),
        a => a.to_string(),
    }
}

/// Turns a command-line source into a manifest source: a bare arXiv id
/// becomes `arxiv:ID`.
fn normalize_source(s: &str) -> String {
    if s.contains(':') {
        s.to_string()
    } else {
        format!("arxiv:{s}")
    }
}

/// Whether a reference run makes a usable entry: lualatex wrote a PDF and
/// exited with status 0, or its first error is an undefined pdfTeX
/// primitive (`\pdfoutput=1` at the top of many arXiv papers), which
/// LuaTeX reports and skips. Returns the tags to add, or why the entry is
/// excluded.
pub fn verdict(r: &run::Reference) -> std::result::Result<Vec<String>, String> {
    let pdftex_primitive = r
        .first_error
        .as_deref()
        .is_some_and(|e| e.starts_with("! Undefined control sequence.") && e.contains("\\pdf"));
    let mut tags = Vec::new();
    if r.pdf.is_some() && (r.exit == Some(0) || (r.exit == Some(1) && pdftex_primitive)) {
        if r.exit != Some(0) {
            tags.push("pdftex-primitives".to_string());
        }
        if r.pages.is_some_and(|p| p >= 50) {
            tags.push("large".into());
        }
        return Ok(tags);
    }
    Err(format!(
        "lualatex {}{}",
        match (r.exit, r.pdf.is_some()) {
            (None, _) => "timed out".to_string(),
            (Some(e), true) => format!("exit {e}"),
            (Some(e), false) => format!("exit {e}, no PDF"),
        },
        r.first_error
            .as_deref()
            .map(|e| format!(": {e}"))
            .unwrap_or_default()
    ))
}

/// A longer limit for documents that take lualatex long.
fn timeout_for(r: &run::Reference) -> Option<u64> {
    (r.seconds > 200.0).then(|| ((r.seconds * 3.0) as u64).max(600))
}

/// Re-examines excluded entries (after a change of the TeX installation
/// or of the acceptance rule): those that lualatex now compiles lose their
/// `exclude` field. Returns whether any entry was included.
pub fn recheck(entries: &[Entry], max_size: u64, jobs: usize, timeout: Duration) -> Result<bool> {
    let path = super::manifest_path();
    let cache = fetch::cache_dir();
    let version = run::lualatex_version();
    let excluded: Vec<&Entry> = entries.iter().filter(|e| e.exclude.is_some()).collect();
    // Fetch first, one after the other, unless the reference is cached
    // (after a change of the acceptance rule).
    let mut ready = Vec::new();
    for e in excluded {
        if run::cached_reference(e, &cache, &version).is_some() {
            ready.push((e.clone(), PathBuf::new()));
            continue;
        }
        match super::ensure_entry(e, max_size) {
            Ok(dir) => ready.push((e.clone(), dir)),
            Err(err) => println!("{}: {err}", e.name),
        }
    }
    let next = AtomicUsize::new(0);
    let checked = Mutex::new(Vec::new());
    std::thread::scope(|s| {
        for _ in 0..jobs.max(1) {
            s.spawn(|| {
                loop {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    let Some((entry, dir)) = ready.get(i) else {
                        break;
                    };
                    let r = run::reference(entry, dir, &cache, &version, timeout, false);
                    checked
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .push((i, r));
                }
            });
        }
    });
    let mut included = 0;
    for (i, r) in checked.into_inner().unwrap_or_else(|e| e.into_inner()) {
        let (entry, _) = &ready[i];
        let outcome = r.and_then(|r| verdict(&r).map(|tags| (tags, timeout_for(&r))));
        match outcome {
            Ok((tags, t)) => {
                included += 1;
                println!("{}: now included", entry.name);
                manifest::update(&path, &entry.name, |e| {
                    e.exclude = None;
                    e.timeout = t;
                    for tag in &tags {
                        if !e.tags.contains(tag) {
                            e.tags.push(tag.clone());
                        }
                    }
                })?;
            }
            Err(why) => {
                println!("{}: still excluded, {why}", entry.name);
                if entry.exclude.as_deref() != Some(&why) {
                    manifest::update(&path, &entry.name, |e| e.exclude = Some(why.clone()))?;
                }
                if let Ok(s) = entry.source()
                    && !entries
                        .iter()
                        .any(|o| o.exclude.is_none() && o.source == entry.source)
                {
                    fetch::remove(&cache, &s);
                }
            }
        }
    }
    println!(
        "recheck: {included} of {} excluded entries now included",
        ready.len()
    );
    Ok(included > 0)
}

/// Adds the sources to the manifest; returns whether all were added.
pub fn add(sources: &[String], opts: &AddOptions) -> Result<bool> {
    if sources.len() > 1 && (opts.main.is_some() || opts.name.is_some() || opts.title.is_some()) {
        return Err("--main, --name and --title need a single source".into());
    }
    let path = super::manifest_path();
    let existing = manifest::read(&path)?;
    let cache = fetch::cache_dir();
    let mut sources: Vec<String> = sources.iter().map(|s| normalize_source(s)).collect();

    // arXiv metadata, and the latest version of ids given without one.
    let arxiv_ids: Vec<String> = sources
        .iter()
        .filter_map(|s| s.strip_prefix("arxiv:").map(str::to_string))
        .collect();
    let papers: Vec<ArxivPaper> = if arxiv_ids.is_empty() {
        Vec::new()
    } else {
        match fetch::arxiv_lookup(&arxiv_ids) {
            Ok(p) => p,
            // Titles and fields are a convenience; versions are not.
            Err(e) if arxiv_ids.iter().all(|id| manifest::has_version(id)) => {
                println!("warning: {e}; adding without titles and fields");
                Vec::new()
            }
            Err(e) => return Err(e),
        }
    };
    let base = |id: &str| -> String {
        if manifest::has_version(id) {
            id.rsplit_once('v').map_or(id, |(b, _)| b).to_string()
        } else {
            id.to_string()
        }
    };
    let paper_of = |id: &str| -> Option<ArxivPaper> {
        papers.iter().find(|p| base(&p.id) == base(id)).cloned()
    };
    for s in &mut sources {
        if let Some(id) = s.strip_prefix("arxiv:")
            && !manifest::has_version(id)
        {
            match paper_of(id) {
                Some(p) => *s = format!("arxiv:{}", p.id),
                None => return Err(format!("{s}: not found by the arXiv API")),
            }
        }
    }

    // Download and detect, one source after the other (polite to servers).
    let mut candidates: Vec<(Entry, PathBuf)> = Vec::new();
    let mut failed = Vec::new();
    for s in &sources {
        let source = Source::parse(s)?;
        let name = opts.name.clone().unwrap_or_else(|| match &source {
            Source::Arxiv(id) => manifest::sanitize(id),
            Source::TexLive(n) => {
                manifest::sanitize(n.trim_end_matches(".doc").trim_end_matches(".source"))
            }
            Source::Url(u) => manifest::sanitize(u.rsplit('/').next().unwrap_or(u)),
        });
        if existing
            .iter()
            .any(|e| e.name == name || (e.source == *s && opts.main.is_none()))
        {
            println!("{name}: already in the manifest");
            continue;
        }
        println!("{name}:");
        let (dir, sha256) = match fetch::ensure(&cache, &source, None, opts.max_size) {
            Ok(x) => x,
            Err(e) => {
                println!("  {e}");
                failed.push(name);
                continue;
            }
        };
        let main = match &opts.main {
            Some(m) => m.clone(),
            None => {
                let found = detect::find_main(&dir);
                if found.len() > 1 {
                    println!("  main file candidates: {}", found.join(", "));
                }
                match found.into_iter().next() {
                    Some(m) => m,
                    None => {
                        println!("  no main file found (give --main)");
                        fetch::remove(&cache, &source);
                        failed.push(name);
                        continue;
                    }
                }
            }
        };
        if !dir.join(&main).is_file() {
            println!("  {main}: no such file in the archive");
            failed.push(name);
            continue;
        }
        let mut tags = detect::detect_tags(&dir, &main);
        let mut title = opts.title.clone();
        match &source {
            Source::Arxiv(id) => {
                tags.insert(0, "arxiv".into());
                if let Some(p) = paper_of(id) {
                    tags.insert(1, arxiv_field(&p.category));
                    if title.is_none() {
                        title = Some(format!(
                            "{} ({}, {})",
                            p.title,
                            p.category,
                            p.published.get(..4).unwrap_or("")
                        ));
                    }
                }
            }
            Source::TexLive(_) => tags.insert(0, "ctan".into()),
            Source::Url(_) => {}
        }
        tags.extend(opts.tags.iter().cloned());
        let mut seen = std::collections::HashSet::new();
        tags.retain(|t| seen.insert(t.clone()));
        println!("  main {main}, tags {}", tags.join(","));
        candidates.push((
            Entry {
                name,
                source: s.clone(),
                sha256,
                main,
                tags,
                title,
                exclude: None,
                timeout: None,
                engine: None,
                prepare: Vec::new(),
                prelude: None,
                also: Vec::new(),
                args: Vec::new(),
            },
            dir,
        ));
    }

    // Reference runs, in parallel.
    if opts.check && !candidates.is_empty() {
        let version = run::lualatex_version();
        let next = AtomicUsize::new(0);
        let checked = Mutex::new(Vec::new());
        std::thread::scope(|s| {
            for _ in 0..opts.jobs.max(1) {
                s.spawn(|| {
                    loop {
                        let i = next.fetch_add(1, Ordering::Relaxed);
                        let Some((entry, dir)) = candidates.get(i) else {
                            break;
                        };
                        let r = run::reference(entry, dir, &cache, &version, opts.timeout, false);
                        checked
                            .lock()
                            .unwrap_or_else(|e| e.into_inner())
                            .push((i, r));
                    }
                });
            }
        });
        for (i, r) in checked.into_inner().unwrap_or_else(|e| e.into_inner()) {
            let entry = &mut candidates[i].0;
            match r {
                Ok(r) => match verdict(&r) {
                    Ok(tags) => {
                        entry.tags.extend(tags);
                        entry.timeout = timeout_for(&r);
                        println!(
                            "{}: lualatex ok, {} page(s), {} run(s), {:.1} s",
                            entry.name,
                            r.pages.unwrap_or(0),
                            r.passes,
                            r.seconds
                        );
                    }
                    Err(why) => {
                        println!("{}: excluded, {why}", entry.name);
                        entry.exclude = Some(why);
                    }
                },
                Err(e) => {
                    println!("{}: excluded, {e}", entry.name);
                    entry.exclude = Some(e);
                }
            }
        }
        // Excluded sources are not kept in the cache, unless an included
        // entry uses the same archive.
        for (e, _) in &candidates {
            let shared = candidates
                .iter()
                .any(|(o, _)| o.exclude.is_none() && o.source == e.source)
                || existing.iter().any(|o| o.source == e.source);
            if e.exclude.is_some()
                && !shared
                && let Ok(s) = e.source()
            {
                fetch::remove(&cache, &s);
            }
        }
    }
    let entries: Vec<Entry> = candidates.into_iter().map(|(e, _)| e).collect();
    manifest::append(&path, &entries)?;
    let included = entries.iter().filter(|e| e.exclude.is_none()).count();
    println!(
        "add: {} entr{} appended to corpus/manifest.toml ({included} included, {} excluded), {} failed{}",
        entries.len(),
        if entries.len() == 1 { "y" } else { "ies" },
        entries.len() - included,
        failed.len(),
        if failed.is_empty() {
            String::new()
        } else {
            format!(" ({})", failed.join(", "))
        }
    );
    Ok(failed.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fields() {
        assert_eq!(arxiv_field("math.AG"), "math");
        assert_eq!(arxiv_field("hep-th"), "physics");
        assert_eq!(arxiv_field("cond-mat.str-el"), "physics");
        assert_eq!(arxiv_field("q-bio.PE"), "q-bio");
        assert_eq!(normalize_source("2101.00001"), "arxiv:2101.00001");
        assert_eq!(normalize_source("texlive:x.doc"), "texlive:x.doc");
    }
}
